//! Restricted read model. No command body, provider response, session or
//! operator-supplied evidence is joined into audit responses.
use super::*;
use identity::Actor;

#[derive(sqlx::FromRow)]
pub struct Entry {
    pub id: i64,
    pub actor: Option<i64>,
    pub action: String,
    pub subject: i64,
    pub created_at: Time,
}

impl PgStore {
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
