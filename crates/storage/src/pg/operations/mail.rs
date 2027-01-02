use super::*;
use application::notifications::reports::{self, DAILY, DailyWindow, ReportMail, SLOW};

impl PgOperations {
    pub async fn schedule_reports(&self) -> Result<()> {
        let now: Time = sqlx::query_scalar("SELECT now()")
            .fetch_one(&self.ordinary)
            .await?;
        let day = DailyWindow::at(now);
        // Only aggregate if someone is due. The unique key also protects concurrent schedulers.
        sqlx::query(
            "INSERT INTO ops_mail(owner_id,kind,source,detail)
             SELECT r.owner_id,$1,$2,
                (SELECT format($3::text,coalesce(sum(requests),0),
                        coalesce(sum(requests) FILTER(WHERE outcome<>'ok'),0))
                 FROM traffic_minutes WHERE bucket>=$4 AND bucket<$5 AND source='passive')
             FROM report_recipients($6) r WHERE r.hour_utc<=$7
               AND NOT EXISTS (SELECT FROM ops_mail m
                               WHERE m.owner_id=r.owner_id AND m.kind=$1 AND m.source=$2)
             ON CONFLICT DO NOTHING",
        )
        .bind(DAILY.kind)
        .bind(day.until.timestamp())
        .bind(DAILY.summary)
        .bind(day.from)
        .bind(day.until)
        .bind(DAILY.scope)
        .bind(day.hour_utc)
        .execute(&self.ordinary)
        .await?;
        sqlx::query(
            "SELECT notify_operators($1,extract(epoch FROM bucket)::bigint,format($2::text,max(max_ms)),$3)
             FROM traffic_minutes CROSS JOIN ops_policy
             WHERE bucket>=now()-make_interval(mins=>$4) AND max_ms>=slow_ms GROUP BY bucket",
        )
        .bind(SLOW.kind)
        .bind(SLOW.summary)
        .bind(SLOW.scope)
        .bind(reports::SLOW_WINDOW_MINUTES)
        .execute(&self.ordinary)
        .await?;
        Ok(())
    }

    /// Recheck the current subscription, address and per-kind permissions before limiting.
    pub async fn next_notice(&self) -> Result<Option<ReportMail>> {
        Ok(sqlx::query(
            "WITH selected AS (
                SELECT m.id,r.recipient FROM ops_mail m
                JOIN unnest($1::text[],$2::text[]) a(kind,scope) ON a.kind=m.kind
                JOIN LATERAL report_recipients(a.scope) r ON r.owner_id=m.owner_id
                WHERE m.state='waiting' AND m.next_attempt<=now() AND r.recipient IS NOT NULL
                ORDER BY m.next_attempt,m.id LIMIT 1 FOR UPDATE OF m SKIP LOCKED
             )
             UPDATE ops_mail m SET attempts=m.attempts+1,next_attempt=now()+make_interval(secs=>$3::int)
             FROM selected s WHERE s.id=m.id RETURNING m.id,s.recipient,m.kind,m.detail,m.attempts",
        )
        .bind(reports::AUDIENCES.map(|(kind, _)| kind).as_slice())
        .bind(reports::AUDIENCES.map(|(_, scope)| scope).as_slice())
        .bind(reports::LEASE_SECONDS)
        .try_map(|row| Ok(ReportMail {
            id: row.try_get("id")?,
            recipient: row.try_get("recipient")?,
            kind: row.try_get("kind")?,
            detail: row.try_get("detail")?,
            attempts: row.try_get("attempts")?,
        }))
        .fetch_optional(&self.ordinary)
        .await?)
    }

    pub async fn sent_notice(&self, notice: &ReportMail, ok: bool) -> Result<()> {
        sqlx::query("UPDATE ops_mail SET state=$3 WHERE id=$1 AND attempts=$2 AND state='waiting'")
            .bind(notice.id)
            .bind(notice.attempts)
            .bind(notice.outcome(ok))
            .execute(&self.ordinary)
            .await?;
        Ok(())
    }
}
