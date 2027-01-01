use super::*;
use application::{
    keys::{Grant, GrantChange, Keys, NewGrant},
    write::Failure,
};

#[derive(Clone)]
pub struct PgKeys {
    pub(super) ordinary: PgPool,
}

impl Keys for PgKeys {
    async fn keys(&self, user: i64, id: Option<i64>) -> std::result::Result<Vec<Grant>, Failure> {
        let rows = sqlx::query_as("SELECT id,label,group_id,active,expires_at,revision,address_policy::text[] address_policy,(SELECT ceiling::text FROM quota_windows WHERE id=grants.window_id) quota FROM grants WHERE user_id=$1 AND ($2::bigint IS NULL OR id=$2::bigint) ORDER BY created_at DESC,id DESC")
            .bind(user).bind(id).fetch_all(&self.ordinary).await.map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(
                |(id, label, group_id, active, expires_at, revision, address_policy, quota)| {
                    Grant {
                        id,
                        label,
                        group_id,
                        active,
                        expires_at,
                        revision,
                        address_policy,
                        quota,
                    }
                },
            )
            .collect())
    }

    async fn create_key(
        &self,
        write: AuthenticatedWrite,
        grant: NewGrant,
        digest: &[u8],
    ) -> std::result::Result<(i64, bool), Failure> {
        let cmd = Command::authenticated(write, "create_key", None);
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            let r=sqlx::query("INSERT INTO grants(id,user_id,group_id,label,expires_at,digest,address_policy)
                SELECT $1,user_id,group_id,$4,$5,$6,$7::text[]::cidr[] FROM memberships WHERE user_id=$2 AND group_id=$3 AND ($5::timestamptz IS NULL OR $5>now())")
                .bind(w.id).bind(w.command.actor).bind(grant.group).bind(grant.label).bind(grant.expiry).bind(digest).bind(grant.address_policy).execute(&mut *w.tx).await.map_err(Error::from)?;
            if r.rows_affected() != 1 {
                return Err(Failure::Forbidden);
            }
        }
        if w.fresh && grant.quota.is_some() {
            entitlements::set_limit(&mut w.tx, w.id, grant.quota).await?
        }
        let fresh = w.fresh;
        Ok((w.commit().await?, fresh))
    }

    async fn change_key(
        &self,
        write: AuthenticatedWrite,
        grant: i64,
        revision: i64,
        change: GrantChange,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(
            write,
            if change.revoke {
                "revoke_key"
            } else {
                "update_key"
            },
            Some(grant),
        );
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            let (current, revoked): (i64, bool) = sqlx::query_as(
                "SELECT revision,revoked FROM grants WHERE id=$1 AND user_id=$2 FOR UPDATE",
            )
            .bind(w.id)
            .bind(w.command.actor)
            .fetch_one(&mut *w.tx)
            .await
            .map_err(Error::from)?;
            if current != revision || revoked {
                return Err(Failure::Stale);
            }
            if let Some(quota) = change.quota {
                entitlements::set_limit(&mut w.tx, w.id, quota).await?
            }
            sqlx::query("UPDATE grants SET label=coalesce($2,label),active=coalesce($3,active),group_id=coalesce($4,group_id),
                expires_at=CASE WHEN $5 THEN $6 ELSE expires_at END, revoked=$7,address_policy=coalesce($8::text[]::cidr[],address_policy),revision=revision+1 WHERE id=$1")
                .bind(w.id).bind(change.label).bind(change.active).bind(change.group).bind(change.expiry.is_some())
                .bind(change.expiry.flatten()).bind(change.revoke).bind(change.address_policy).execute(&mut *w.tx).await.map_err(Error::from)?;
        }
        w.commit().await?;
        Ok(())
    }

    async fn default_group(&self, user: i64) -> std::result::Result<i64, Failure> {
        sqlx::query_scalar("SELECT group_id FROM routing_defaults JOIN memberships USING(group_id) WHERE user_id=$1")
          .bind(user).fetch_optional(&self.ordinary).await.map_err(Error::from)?.ok_or(Failure::Forbidden)
    }
}
