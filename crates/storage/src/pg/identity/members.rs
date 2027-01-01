use crate::pg::*;
use access::identity::GrantInvalidation;
use application::{
    members::{Create, Manage},
    write::Failure,
};
use core_types::GroupId;

#[derive(Clone)]
pub struct PgMemberAdmin {
    pub(in crate::pg) ordinary: PgPool,
}

impl Create for PgMemberAdmin {
    async fn create_member(
        &self,
        write: AuthenticatedWrite,
        name: String,
        verifier: String,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "create_member", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("INSERT INTO users(id,name,verifier) VALUES($1,$2,$3)")
                .bind(w.id)
                .bind(name)
                .bind(verifier)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            identity::provision_user(&mut w.tx, w.id).await?;
        }
        Ok(w.commit().await?)
    }
}

impl Manage for PgMemberAdmin {
    async fn change_members(
        &self,
        write: AuthenticatedWrite,
        change: application::members::Change,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "change_members", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let (users, revisions): (Vec<_>, Vec<_>) = change
                .targets()
                .iter()
                .map(|(id, revision)| (id.get(), *revision))
                .unzip();
            let updated = sqlx::query(
                "WITH targets AS MATERIALIZED (
                   SELECT u.id FROM users u JOIN unnest($1::bigint[],$2::bigint[]) t(id,revision) USING(id,revision)
                   WHERE NOT u.admin AND u.enabled ORDER BY u.id FOR UPDATE OF u
                 )
                 UPDATE users SET revision=revision+1 WHERE id IN(SELECT id FROM targets)",
            )
            .bind(&users)
            .bind(revisions)
            .execute(&mut *w.tx)
            .await.map_err(Error::from)?
            .rows_affected();
            change.check_targets(updated as usize)?;
            let requested_groups = change
                .requested_groups()
                .map(|groups| groups.iter().map(|id| id.get()).collect::<Vec<_>>());
            let present_groups: i64 = if let Some(groups) = &requested_groups {
                sqlx::query_scalar("SELECT count(*) FROM groups WHERE id=ANY($1)")
                    .bind(groups)
                    .fetch_one(&mut *w.tx)
                    .await
                    .map_err(Error::from)?
            } else {
                0
            };
            let edit = change.decide(present_groups as usize)?;
            if let Some(groups) = edit.replace_groups {
                let groups = groups.iter().map(|id| id.get()).collect::<Vec<_>>();
                sqlx::query(
                    "SELECT id FROM memberships WHERE user_id=ANY($1) ORDER BY id FOR UPDATE",
                )
                .bind(&users)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
                invalidate_grants(&mut w.tx, &users, GrantInvalidation::Revoke, &groups).await?;
                sqlx::query(
                    "UPDATE subscriptions SET revoked_at=now(),revision=revision+1
                    WHERE user_id=ANY($1) AND group_id<>ALL($2) AND revoked_at IS NULL",
                )
                .bind(&users)
                .bind(&groups)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
                sqlx::query("DELETE FROM memberships WHERE user_id=ANY($1) AND group_id<>ALL($2)")
                    .bind(&users)
                    .bind(&groups)
                    .execute(&mut *w.tx)
                    .await
                    .map_err(Error::from)?;
                sqlx::query("INSERT INTO memberships(user_id,group_id) SELECT u,g FROM unnest($1::bigint[]) u CROSS JOIN unnest($2::bigint[]) g ON CONFLICT DO NOTHING")
                    .bind(&users).bind(&groups).execute(&mut *w.tx).await.map_err(Error::from)?;
            }
            sqlx::query("UPDATE capacity SET ceiling=coalesce($2,ceiling),rpm=coalesce($3,rpm) WHERE kind='user' AND resource_id=ANY($1)")
                .bind(&users).bind(edit.capacity).bind(edit.rpm).execute(&mut *w.tx).await.map_err(Error::from)?;
            sqlx::query("INSERT INTO audit(actor,action,subject) SELECT $1,'change_members',unnest($2::bigint[])")
                .bind(w.command.actor).bind(&users).execute(&mut *w.tx).await.map_err(Error::from)?;
        }
        w.commit().await?;
        Ok(())
    }

    async fn maintain_member(
        &self,
        write: AuthenticatedWrite,
        member: i64,
        expected: i64,
        name: Option<String>,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(
            write,
            if name.is_some() {
                "rename_member"
            } else {
                "delete_member"
            },
            Some(member),
        );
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
            .await
            .map_err(Error::from)?
            .ok_or(Error::Stale)?;
            if delete {
                end_member_access(&mut w.tx, w.id, GrantInvalidation::Revoke).await?;
            }
        }
        w.commit().await?;
        Ok(())
    }

    async fn change_rpm(
        &self,
        write: AuthenticatedWrite,
        member: i64,
        group: GroupId,
        rpm: Option<i32>,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "group_rpm", Some(member));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE memberships SET rpm_override=$3 WHERE user_id=$1 AND group_id=$2 RETURNING id")
                .bind(w.id).bind(group.get()).bind(rpm).fetch_one(&mut *w.tx).await.map_err(Error::from)?;
        }
        w.commit().await?;
        Ok(())
    }

    async fn set_enabled(
        &self,
        write: AuthenticatedWrite,
        member: i64,
        revision: i64,
        enabled: bool,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "user_status", Some(member));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE users SET enabled=$3,revision=revision+1,password_generation=password_generation+1
                WHERE id=$1 AND revision=$2 AND NOT admin AND deleted_at IS NULL AND enabled<>$3 RETURNING id")
                .bind(w.id).bind(revision).bind(enabled).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Stale)?;
            if let Some(invalidation) = GrantInvalidation::for_status(enabled) {
                end_member_access(&mut w.tx, w.id, invalidation).await?;
            }
        }
        w.commit().await?;
        Ok(())
    }
}

async fn end_member_access(
    tx: &mut Tx<'_>,
    member: i64,
    invalidation: GrantInvalidation,
) -> Result<()> {
    sqlx::query("DELETE FROM sessions WHERE user_id=$1")
        .bind(member)
        .execute(&mut **tx)
        .await?;
    invalidate_grants(tx, &[member], invalidation, &[]).await
}

async fn invalidate_grants(
    tx: &mut Tx<'_>,
    members: &[i64],
    invalidation: GrantInvalidation,
    retained_groups: &[i64],
) -> Result<()> {
    let revoke = matches!(invalidation, GrantInvalidation::Revoke);
    sqlx::query(
        "UPDATE grants SET active=false,revoked=revoked OR $3,revision=revision+1
        WHERE user_id=ANY($1) AND group_id<>ALL($2)
          AND CASE WHEN $3 THEN NOT revoked ELSE active END",
    )
    .bind(members)
    .bind(retained_groups)
    .bind(revoke)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
