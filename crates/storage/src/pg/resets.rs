use super::*;

use application::resets::{Claim, ResetAuthorization};
use application::resources::checks::Credential;
use sqlx::Row;

#[derive(Clone)]
pub struct PgResets {
    pub(super) ordinary: PgPool,
}

impl PgResets {
    pub async fn reset_authorization(&self, account: i64) -> Result<ResetAuthorization> {
        sqlx::query(
            "SELECT account_id,provider,sealed,generation,expires_at,binding_id
            FROM account_authorizations g JOIN accounts a ON g.account_id=a.id
            WHERE account_id=$1 AND a.enabled AND NOT a.direct AND a.platform='claude'
            AND expires_at>now()",
        )
        .bind(account)
        .try_map(|row| {
            Ok(ResetAuthorization {
                auth: oauth::credential(&row)?,
                binding_id: row.try_get("binding_id")?,
            })
        })
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Denied)
    }

    pub async fn claim_reset(
        &self,
        write: AuthenticatedWrite,
        auth: &Credential,
        ticket: &str,
    ) -> Result<Claim> {
        let cmd = Command::authenticated(write, command::REDEEM_RESET, None);
        let mut write = command::begin_admin(&self.ordinary, cmd).await?;
        let fresh = write.fresh;
        if fresh {
            sqlx::query(
                "SELECT 1 FROM account_authorizations g JOIN accounts a ON a.id=g.account_id
                WHERE a.id=$1 AND a.enabled AND g.generation=$2 AND g.expires_at>now() FOR SHARE",
            )
            .bind(auth.account_id)
            .bind(auth.generation)
            .fetch_optional(&mut *write.tx)
            .await?
            .ok_or(Error::Stale)?;
            sqlx::query(
                "INSERT INTO manual_resets(id,account_id,ticket) VALUES($1,$2,$3)
                ON CONFLICT DO NOTHING RETURNING id",
            )
            .bind(write.id)
            .bind(auth.account_id)
            .bind(ticket)
            .fetch_optional(&mut *write.tx)
            .await?
            .ok_or(Error::Conflict)?;
        }
        Ok(Claim::committed(write.commit().await?, fresh))
    }

    pub async fn reset_outcome(&self, id: i64) -> Result<String> {
        Ok(
            sqlx::query_scalar("SELECT outcome FROM manual_resets WHERE id=$1")
                .bind(id)
                .fetch_one(&self.ordinary)
                .await?,
        )
    }

    pub async fn finish_reset(&self, id: i64, outcome: &str) -> Result<()> {
        sqlx::query("UPDATE manual_resets SET outcome=$2 WHERE id=$1 AND outcome='review'")
            .bind(id)
            .bind(outcome)
            .execute(&self.ordinary)
            .await?;
        Ok(())
    }
}
