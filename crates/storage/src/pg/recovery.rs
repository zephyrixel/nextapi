use super::*;
use sqlx::postgres::PgListener;
use std::time::Duration;

impl PgRecovery {
    /// Subscribe before taking the initial snapshot, then sleep until the
    /// earliest known outstanding deadline or a newly committed intent.
    pub async fn supervise(&self) -> Result<()> {
        let mut failures = 0;
        loop {
            match self.watch_deadlines(&mut failures).await {
                Err(Error::Unavailable | Error::CommitUnknown) if failures < 5 => {
                    // The listener and its deadline snapshot must be replaced
                    // together. Re-read durable facts after an uncertain commit.
                    tokio::time::sleep(Duration::from_millis(250 << failures)).await;
                    failures += 1;
                }
                result => return result,
            }
        }
    }

    async fn watch_deadlines(&self, failures: &mut u32) -> Result<()> {
        let mut listener = PgListener::connect_with(&self.recovery).await?;
        listener.listen("nextapi_due").await?;
        loop {
            let due:Option<(i64,Time,bool)>=sqlx::query_as("SELECT id,due,false FROM (
                SELECT id,expires_at due FROM calls WHERE state IN ('running','waiting')
                UNION ALL SELECT call_id,expires_at FROM image_jobs WHERE state='queued'
                UNION ALL SELECT call_id,retain_until FROM image_jobs WHERE state='completed'
                UNION ALL SELECT h.id,h.release_by FROM holds h JOIN reviews r ON r.call_id=h.id WHERE h.active
              ) AS pending
              UNION ALL
              SELECT w.business_id,coalesce(s.observed_at,w.available_at),true
                FROM work w LEFT JOIN refund_results s ON s.action_id=w.business_id
                WHERE w.action_kind='refund' AND (w.status='uncertain' OR s.action_id IS NOT NULL)
              ORDER BY due,id LIMIT 1")
                .fetch_optional(&self.recovery).await?;
            let Some((id, deadline, refund)) = due else {
                // recv() would hide a reconnect and wait past jobs whose
                // notification was lost while the connection was down.
                listener.try_recv().await?;
                *failures = 0;
                continue;
            };
            let mut next = deadline.timestamp_millis();
            loop {
                let delay = (next - chrono::Utc::now().timestamp_millis()).max(0) as u64;
                tokio::select! {
                    _=tokio::time::sleep(Duration::from_millis(delay))=>break,
                    msg=listener.try_recv()=>{
                        let Some(msg)=msg? else{break};
                        if let Ok(at)=msg.payload().parse::<i64>() {next=next.min(at)}
                    }
                }
            }
            if deadline <= chrono::Utc::now() {
                if refund {
                    self.recover_refund(id).await?
                } else {
                    self.recover(id).await?
                }
            }
            *failures = 0;
        }
    }

    pub async fn pending(&self) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM calls WHERE state IN ('running','waiting','review')",
        )
        .fetch_one(&self.recovery)
        .await?)
    }
}
