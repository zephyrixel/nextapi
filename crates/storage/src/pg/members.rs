use super::*;
use core_types::{GroupId, UserId};

#[derive(Clone)]
pub struct PgMembers {
    pub(super) ordinary: PgPool,
}

pub struct MemberChange {
    pub members: Vec<(UserId, i64)>,
    pub capacity: Option<i32>,
    pub rpm: Option<i32>,
    pub groups: Option<Vec<GroupId>>,
}

#[derive(Clone)]
pub struct PgMemberAdmin {
    pub(super) ordinary: PgPool,
}

impl PgMemberAdmin {
    pub async fn create_member(&self, cmd: Command, name: String, verifier: String) -> Result<i64> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("INSERT INTO users(id,name,verifier) VALUES($1,$2,$3)")
                .bind(w.id)
                .bind(name)
                .bind(verifier)
                .execute(&mut *w.tx)
                .await?;
            accounts::provision_user(&mut w.tx, w.id).await?;
        }
        w.commit().await
    }

    pub async fn change_members(&self, cmd: Command, change: MemberChange) -> Result<()> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let (users, revisions): (Vec<_>, Vec<_>) = change
                .members
                .into_iter()
                .map(|(id, revision)| (id.get(), revision))
                .unzip();
            let count=sqlx::query("WITH targets AS MATERIALIZED (
                SELECT u.id FROM users u JOIN unnest($1::bigint[],$2::bigint[]) t(id,revision) USING(id,revision)
                WHERE NOT u.admin AND u.enabled ORDER BY u.id FOR UPDATE OF u)
                UPDATE users SET revision=revision+1 WHERE id IN(SELECT id FROM targets)")
                .bind(&users).bind(revisions).execute(&mut *w.tx).await?.rows_affected();
            if count != users.len() as u64 {
                return Err(Error::Stale);
            }
            if let Some(groups) = change.groups {
                let groups: Vec<_> = groups.into_iter().map(GroupId::get).collect();
                let allowed: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM groups WHERE id=ANY($1)")
                        .bind(&groups)
                        .fetch_one(&mut *w.tx)
                        .await?;
                if allowed != groups.len() as i64 {
                    return Err(Error::Denied);
                }
                sqlx::query(
                    "SELECT id FROM memberships WHERE user_id=ANY($1) ORDER BY id FOR UPDATE",
                )
                .bind(&users)
                .execute(&mut *w.tx)
                .await?;
                sqlx::query(
                    "UPDATE grants SET active=false,revoked=true,revision=revision+1
                    WHERE user_id=ANY($1) AND group_id<>ALL($2) AND NOT revoked",
                )
                .bind(&users)
                .bind(&groups)
                .execute(&mut *w.tx)
                .await?;
                sqlx::query(
                    "UPDATE subscriptions SET revoked_at=now(),revision=revision+1
                    WHERE user_id=ANY($1) AND group_id<>ALL($2) AND revoked_at IS NULL",
                )
                .bind(&users)
                .bind(&groups)
                .execute(&mut *w.tx)
                .await?;
                sqlx::query("DELETE FROM memberships WHERE user_id=ANY($1) AND group_id<>ALL($2)")
                    .bind(&users)
                    .bind(&groups)
                    .execute(&mut *w.tx)
                    .await?;
                sqlx::query("INSERT INTO memberships(user_id,group_id) SELECT u,g FROM unnest($1::bigint[]) u CROSS JOIN unnest($2::bigint[]) g ON CONFLICT DO NOTHING")
                    .bind(&users).bind(&groups).execute(&mut *w.tx).await?;
            }
            sqlx::query("UPDATE capacity SET ceiling=coalesce($2,ceiling),rpm=coalesce($3,rpm) WHERE kind='user' AND resource_id=ANY($1)")
                .bind(&users).bind(change.capacity).bind(change.rpm).execute(&mut *w.tx).await?;
            sqlx::query("INSERT INTO audit(actor,action,subject) SELECT $1,'change_members',unnest($2::bigint[])")
                .bind(w.command.actor).bind(&users).execute(&mut *w.tx).await?;
        }
        w.commit().await?;
        Ok(())
    }

    pub async fn maintain_member(
        &self,
        cmd: Command,
        expected: i64,
        name: Option<String>,
    ) -> Result<()> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let delete = name.is_none();
            sqlx::query(
                "UPDATE users SET display_name=coalesce($3,display_name),revision=revision+1,
                enabled=enabled AND NOT $4,deleted_at=CASE WHEN $4 THEN clock_timestamp() END
                WHERE id=$1 AND revision=$2 AND NOT admin AND deleted_at IS NULL RETURNING id",
            )
            .bind(w.id)
            .bind(expected)
            .bind(name)
            .bind(delete)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Stale)?;
            if delete {
                sqlx::query("DELETE FROM sessions WHERE user_id=$1")
                    .bind(w.id)
                    .execute(&mut *w.tx)
                    .await?;
                sqlx::query("UPDATE grants SET active=false,revoked=true,revision=revision+1 WHERE user_id=$1 AND NOT revoked").bind(w.id).execute(&mut *w.tx).await?;
            }
        }
        w.commit().await?;
        Ok(())
    }

    pub async fn change_rpm(&self, cmd: Command, group: GroupId, rpm: Option<i32>) -> Result<()> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE memberships SET rpm_override=$3 WHERE user_id=$1 AND group_id=$2 RETURNING id")
                .bind(w.id).bind(group.get()).bind(rpm).fetch_one(&mut *w.tx).await?;
        }
        w.commit().await?;
        Ok(())
    }

    pub async fn set_enabled(&self, cmd: Command, revision: i64, enabled: bool) -> Result<()> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE users SET enabled=$3,revision=revision+1,password_generation=password_generation+1
                WHERE id=$1 AND revision=$2 AND NOT admin AND deleted_at IS NULL AND enabled<>$3 RETURNING id")
                .bind(w.id).bind(revision).bind(enabled).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
            if !enabled {
                sqlx::query("DELETE FROM sessions WHERE user_id=$1")
                    .bind(w.id)
                    .execute(&mut *w.tx)
                    .await?;
                sqlx::query("UPDATE grants SET active=false,revision=revision+1 WHERE user_id=$1 AND active")
                    .bind(w.id).execute(&mut *w.tx).await?;
            }
        }
        w.commit().await?;
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct PublicPriceRow {
    pub group_id: i64,
    pub platform: String,
    pub model: String,
    pub dimension: String,
    pub price: String,
    pub denominator: String,
    pub output: Option<String>,
    pub cached: Option<String>,
}
#[derive(Debug)]
pub struct PublicPrice {
    pub group_id: GroupId,
    pub platform: String,
    pub model: String,
    pub dimension: String,
    pub price: String,
    pub denominator: String,
    pub output: Option<String>,
    pub cached: Option<String>,
}

impl PgMembers {
    pub async fn public_prices(&self, groups: &[GroupId]) -> Result<Vec<PublicPrice>> {
        let groups = groups.iter().map(|group| group.get()).collect::<Vec<_>>();
        let rows: Vec<PublicPriceRow> = sqlx::query_as("SELECT DISTINCT p.group_id,coalesce(r.adapter,c.platform) platform,p.model,p.dimension,p.unit_price::text price,p.denominator::text denominator,
            p.output_unit_price::text output,p.cached_input_unit_price::text cached FROM prices p JOIN channels c ON c.group_id=p.group_id
            JOIN routes r ON r.group_id=p.group_id AND r.model=p.model
            WHERE p.group_id=ANY($1) AND p.starts_at<=now() AND p.ends_at>now() ORDER BY platform,p.model,p.dimension LIMIT 500")
            .bind(groups).fetch_all(&self.ordinary).await?;
        rows.into_iter()
            .map(|row| {
                Ok(PublicPrice {
                    group_id: row.group_id.try_into()?,
                    platform: row.platform,
                    model: row.model,
                    dimension: row.dimension,
                    price: row.price,
                    denominator: row.denominator,
                    output: row.output,
                    cached: row.cached,
                })
            })
            .collect()
    }
    pub async fn is_admin(&self, user: UserId) -> Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT admin AND enabled FROM users WHERE id=$1")
                .bind(user.get())
                .fetch_one(&self.ordinary)
                .await?,
        )
    }
}

impl PgMembers {
    pub async fn login_consent(&self, user: i64, revision: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO login_consents(user_id,revision) VALUES($1,$2) ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(revision)
        .execute(&self.ordinary)
        .await?;
        Ok(())
    }
}
