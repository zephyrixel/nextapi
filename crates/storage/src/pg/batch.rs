use super::*;
use production::Access;

#[derive(sqlx::FromRow)]
pub struct Remote {
    pub id: i64,
    pub model: String,
    pub protocol: String,
    pub input_name: String,
    pub remote_name: Option<String>,
    pub output_name: Option<String>,
    pub cleanup: bool,
    #[sqlx(flatten)]
    pub access: Access,
}

impl PgStore {
    pub async fn index_batch_input(&self, id: i64, input: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO batch_files(call_id,binding_id,input_name)
            SELECT call_id,binding_id,$2 FROM image_jobs WHERE call_id=$1 AND state='sending'
              AND platform='gemini' AND expires_at>now() RETURNING call_id",
        )
        .bind(id)
        .bind(input)
        .fetch_one(&self.ordinary)
        .await?;
        Ok(())
    }

    pub async fn submitted_batch(&self, id: i64, remote: &str) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        finish::Root::lock(&mut tx, id).await?;
        sqlx::query("WITH expiry AS (UPDATE calls SET expires_at=now()+interval '23 hours'
                  WHERE id=$1 AND state='running' AND expires_at>clock_timestamp() RETURNING id,expires_at),
              waiting AS (UPDATE image_jobs i SET expires_at=e.expires_at,
                  retain_until=e.expires_at+make_interval(hours=>s.retention_hours)
                  FROM expiry e,image_stores s WHERE i.call_id=e.id AND i.state='sending' AND i.storage_profile=s.id RETURNING i.call_id)
              UPDATE batch_files f SET remote_name=$2,next_poll=now() FROM waiting w
              WHERE w.call_id=f.call_id AND remote_name IS NULL RETURNING f.call_id")
            .bind(id).bind(remote).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn remote_batch(&self) -> Result<Option<Remote>> {
        Ok(sqlx::query_as("WITH due AS (
            SELECT call_id FROM batch_files WHERE next_poll<=now() OR cleanup_at<=now()
             ORDER BY least(next_poll,cleanup_at) LIMIT 1 FOR UPDATE SKIP LOCKED
        ), claim AS (
            UPDATE batch_files b SET next_poll=CASE WHEN next_poll IS NOT NULL THEN now()+interval '2 minutes' END,
               cleanup_at=CASE WHEN cleanup_at IS NOT NULL THEN now()+interval '10 minutes' END
            FROM due d WHERE b.call_id=d.call_id RETURNING b.*
        ) SELECT j.call_id id,c.model,j.protocol,b.input_name,b.remote_name,b.output_name,b.cleanup_at IS NOT NULL cleanup,
              r.owner_id,r.provider,r.sealed,r.proxy_name proxy,r.groups
          FROM claim b JOIN image_jobs j USING(call_id) JOIN calls c ON c.id=j.call_id
          JOIN media_routes r ON r.account_id=j.account_id AND r.group_id=j.group_id AND r.binding_id=b.binding_id AND r.model=c.model
          JOIN grants k ON k.id=c.grant_id AND k.user_id=c.user_id AND k.group_id=c.group_id
          JOIN users u ON u.id=c.user_id JOIN quotes q ON q.id=c.id
          WHERE b.cleanup_at IS NOT NULL OR (c.state='running' AND j.state='sending'
             AND u.enabled AND k.active AND k.revision=q.grant_revision AND (k.expires_at IS NULL OR k.expires_at>now()))")
            .fetch_optional(&self.ordinary).await?)
    }

    pub async fn batch_output(&self, id: i64, output: &str) -> Result<()> {
        sqlx::query(
            "UPDATE batch_files SET output_name=$2 WHERE call_id=$1 AND next_poll IS NOT NULL
            AND (output_name IS NULL OR output_name=$2) AND input_name<>$2 RETURNING call_id",
        )
        .bind(id)
        .bind(output)
        .fetch_one(&self.ordinary)
        .await?;
        Ok(())
    }
    pub async fn cleaned_batch(&self, id: i64) -> Result<()> {
        sqlx::query(
            "UPDATE batch_files SET cleanup_at=NULL WHERE call_id=$1 AND cleanup_at IS NOT NULL",
        )
        .bind(id)
        .execute(&self.ordinary)
        .await?;
        Ok(())
    }
}
