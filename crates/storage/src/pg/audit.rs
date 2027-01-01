//! Audit history and its independent retention policy. Never join command
//! bodies, provider responses, sessions or evidence into audit responses.
use super::*;
use access::Actor;
use application::{
    audit::{Audit, Entry, Retention},
    write::Failure,
};

#[derive(sqlx::FromRow)]
struct AuditPolicy {
    revision: String,
    retention_days: Option<i32>,
}

#[derive(sqlx::FromRow)]
struct EntryRow {
    id: i64,
    actor: Option<i64>,
    action: String,
    subject: i64,
    created_at: Time,
}

#[derive(Clone)]
pub struct PgAudit {
    pub(super) ordinary: PgPool,
}

impl Audit for PgAudit {
    async fn audit_entries(
        &self,
        before: Option<i64>,
        id: Option<i64>,
        limit: i64,
    ) -> std::result::Result<Vec<Entry>, Failure> {
        let rows: Vec<EntryRow> = sqlx::query_as(
            "SELECT id,actor,action,subject,created_at FROM audit
            WHERE ($1::bigint IS NULL OR id<$1) AND ($2::bigint IS NULL OR id=$2)
            ORDER BY id DESC LIMIT $3",
        )
        .bind(before)
        .bind(id)
        .bind(limit)
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(|row| Entry {
                id: row.id,
                actor: row.actor,
                action: row.action,
                subject: row.subject,
                created_at: row.created_at,
            })
            .collect())
    }

    async fn audit_policy(&self) -> std::result::Result<Retention, Failure> {
        let row: AuditPolicy =
            sqlx::query_as("SELECT revision::text, retention_days FROM audit_policy")
                .fetch_one(&self.ordinary)
                .await
                .map_err(Error::from)?;
        Ok(Retention {
            revision: row.revision,
            retention_days: row.retention_days,
        })
    }

    async fn confirmation(
        &self,
        actor: i64,
        digest: &[u8],
    ) -> std::result::Result<Option<Time>, Failure> {
        Ok(sqlx::query_scalar(
            "SELECT confirmed_at FROM compliance_confirmations
            WHERE actor=$1 AND notice_digest=$2",
        )
        .bind(actor)
        .bind(digest)
        .fetch_optional(&self.ordinary)
        .await
        .map_err(Error::from)?)
    }

    async fn save_audit_policy(
        &self,
        write: AuthenticatedWrite,
        policy: Retention,
    ) -> std::result::Result<i64, Failure> {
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
            .await
            .map_err(Error::from)?
            .ok_or(Error::Stale)?;
        }
        Ok(w.commit().await?)
    }

    async fn confirm_notice(
        &self,
        actor: &Actor,
        digest: &[u8],
    ) -> std::result::Result<(), Failure> {
        let mut tx = self.ordinary.begin().await.map_err(Error::from)?;
        sqlx::query(
            "SELECT id FROM users WHERE id=$1 AND enabled AND admin AND revision=$2 FOR SHARE",
        )
        .bind(actor.id)
        .bind(actor.revision)
        .fetch_optional(&mut *tx)
        .await
        .map_err(Error::from)?
        .ok_or(Error::Forbidden)?;
        sqlx::query("WITH accepted AS (
            INSERT INTO compliance_confirmations(actor,notice_digest) VALUES($1,$2)
            ON CONFLICT (actor,notice_digest) DO NOTHING RETURNING id)
            INSERT INTO audit(actor,action,subject) SELECT $1,'confirm_compliance',id FROM accepted")
            .bind(actor.id).bind(digest).execute(&mut *tx).await.map_err(Error::from)?;
        tx.commit().await.map_err(Error::from)?;
        Ok(())
    }
}

impl PgAudit {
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
}
