//! Audit history and its independent retention policy. Never join command
//! bodies, provider responses, sessions or evidence into audit responses.
use super::*;
use access::Actor;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(sqlx::FromRow, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AuditPolicy {
    revision: String,
    /// Null keeps all events. A write must explicitly choose a retention policy.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true, minimum = 30, maximum = 3650)]
    retention_days: Option<i32>,
}

#[derive(sqlx::FromRow)]
pub struct Entry {
    pub id: i64,
    pub actor: Option<i64>,
    pub action: String,
    pub subject: i64,
    pub created_at: Time,
}

#[derive(Clone)]
pub struct PgAudit {
    pub(super) ordinary: PgPool,
}

impl PgAudit {
    pub async fn audit_entries(
        &self,
        before: Option<i64>,
        id: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Entry>> {
        Ok(sqlx::query_as(
            "SELECT id,actor,action,subject,created_at FROM audit
            WHERE ($1::bigint IS NULL OR id<$1) AND ($2::bigint IS NULL OR id=$2)
            ORDER BY id DESC LIMIT $3",
        )
        .bind(before)
        .bind(id)
        .bind(limit)
        .fetch_all(&self.ordinary)
        .await?)
    }

    pub async fn audit_policy(&self) -> Result<AuditPolicy> {
        Ok(
            sqlx::query_as("SELECT revision::text, retention_days FROM audit_policy")
                .fetch_one(&self.ordinary)
                .await?,
        )
    }

    pub async fn confirmation(&self, actor: i64, digest: &[u8]) -> Result<Option<Time>> {
        Ok(sqlx::query_scalar(
            "SELECT confirmed_at FROM compliance_confirmations
            WHERE actor=$1 AND notice_digest=$2",
        )
        .bind(actor)
        .bind(digest)
        .fetch_optional(&self.ordinary)
        .await?)
    }
}

impl PgAudit {
    pub async fn save_audit_policy(
        &self,
        write: AuthenticatedWrite,
        policy: AuditPolicy,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "audit_retention", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE audit_policy SET retention_days=$1, revision=revision+1
                 WHERE revision::text=$2 RETURNING revision",
            )
            .bind(policy.retention_days)
            .bind(policy.revision)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Stale)?;
        }
        w.commit().await
    }

    pub async fn prune_audit(&self) -> Result<()> {
        // A batch holds the policy row until its receipt commits. Other workers
        // skip this tick, and a concurrent policy change cannot race the cutoff.
        sqlx::query(
            "WITH expired AS (
                SELECT id FROM audit
                WHERE created_at < (
                    SELECT now() - retention_days * interval '24 hours' FROM audit_policy
                    WHERE retention_days IS NOT NULL FOR UPDATE SKIP LOCKED
                )
                ORDER BY created_at, id LIMIT 1000 FOR UPDATE SKIP LOCKED
             ), removed AS (
                DELETE FROM audit WHERE id IN (SELECT id FROM expired) RETURNING 1
             )
             INSERT INTO audit(action, subject)
             SELECT 'audit_expired', count(*) FROM removed HAVING count(*) > 0",
        )
        .execute(&self.ordinary)
        .await?;
        Ok(())
    }

    pub async fn confirm_notice(&self, actor: &Actor, digest: &[u8]) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        sqlx::query(
            "SELECT id FROM users WHERE id=$1 AND enabled AND admin AND revision=$2 FOR SHARE",
        )
        .bind(actor.id)
        .bind(actor.revision)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Forbidden)?;
        sqlx::query("WITH accepted AS (
            INSERT INTO compliance_confirmations(actor,notice_digest) VALUES($1,$2)
            ON CONFLICT (actor,notice_digest) DO NOTHING RETURNING id)
            INSERT INTO audit(actor,action,subject) SELECT $1,'confirm_compliance',id FROM accepted")
            .bind(actor.id).bind(digest).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
}
