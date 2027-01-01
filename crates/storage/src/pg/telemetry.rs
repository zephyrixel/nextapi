use super::*;
use access::Actor;
use application::write::Failure;
use application::operations::{BackupStatus, LogLevel, Cleanup, CleanupChange, CleanupPreview, OpsPolicy, TrafficBucket, TrafficFilter};
use core_types::{GrantId, GroupId, UserId};

#[derive(sqlx::FromRow)]
struct OpsPolicyRow {
    revision: i64,
    passive: bool,
    active: bool,
    retention_days: i32,
    slow_ms: i32,
    hidden_models: Vec<String>,
}

impl From<OpsPolicyRow> for OpsPolicy {
    fn from(row: OpsPolicyRow) -> Self {
        Self {

            revision: row.revision,
            passive: row.passive,
            active: row.active,
            retention_days: row.retention_days,
            slow_ms: row.slow_ms,
            hidden_models: row.hidden_models,

        }
    }
}

#[derive(sqlx::FromRow)]
struct TrafficBucketRow {
    bucket: String,
    dimension: String,
    requests: i64,
    errors: i64,
    units: String,
    billed: String,
    max_ms: i64,
}

impl From<TrafficBucketRow> for TrafficBucket {
    fn from(row: TrafficBucketRow) -> Self {
        Self {

            bucket: row.bucket,
            dimension: row.dimension,
            requests: row.requests,
            errors: row.errors,
            units: row.units,
            billed: row.billed,
            max_ms: row.max_ms,

        }
    }
}

#[derive(sqlx::FromRow)]
struct CleanupRow {
    id: i64,
    cutoff: String,
    status: String,
    removed: i64,
    created_at: String,
}

impl From<CleanupRow> for Cleanup {
    fn from(row: CleanupRow) -> Self {
        Self {

            id: row.id,
            cutoff: row.cutoff,
            status: row.status,
            removed: row.removed,
            created_at: row.created_at,

        }
    }
}

#[derive(sqlx::FromRow)]
struct CleanupPreviewRow {
    buckets: i64,
    probes: i64,
    errors: i64,
}

impl From<CleanupPreviewRow> for CleanupPreview {
    fn from(row: CleanupPreviewRow) -> Self {
        Self {

            buckets: row.buckets,
            probes: row.probes,
            errors: row.errors,

        }
    }
}

impl PgOperations {
    pub async fn cleanup_preview(&self, cutoff: Time) -> Result<CleanupPreview> {
        sqlx::query_as::<_, CleanupPreviewRow>("SELECT (SELECT count(*) FROM traffic_minutes WHERE bucket<$1) buckets,
           (SELECT count(*) FROM probe_samples WHERE sampled_at<$1) probes,
           (SELECT count(*) FROM gateway_errors WHERE observed_at<$1 AND resolved_at IS NOT NULL) errors
           FROM ops_policy WHERE $1<=now()-make_interval(days=>retention_days)")
           .bind(cutoff).fetch_optional(&self.ordinary).await?.map(Into::into).ok_or(Error::Denied)
    }

    pub async fn cleanup_tasks(&self) -> Result<Vec<Cleanup>> {
        Ok(sqlx::query_as::<_, CleanupRow>("SELECT id,cutoff::text,status,removed,created_at::text FROM cleanup_tasks t ORDER BY t.id DESC LIMIT 50")
         .fetch_all(&self.ordinary).await?.into_iter().map(Into::into).collect())
    }

    pub async fn ops_policy(&self) -> Result<OpsPolicy> {
        Ok(sqlx::query_as::<_, OpsPolicyRow>("SELECT revision,active,passive,retention_days,slow_ms,hidden_models FROM ops_policy")
          .fetch_one(&self.ordinary).await?.into())
    }
}

#[derive(Clone)]
pub struct PgTrafficReports {
    pub(super) ordinary: PgPool,
}

impl PgTrafficReports {
    pub async fn traffic_buckets(
        &self,
        actor: &Actor,
        q: TrafficFilter<'_>,
    ) -> Result<Vec<TrafficBucket>> {
        let (global, scoped) = q.access(actor)?;
        Ok(sqlx::query_as::<_, TrafficBucketRow>("WITH selected AS (
          SELECT CASE WHEN $3='total' THEN '' ELSE date_trunc($3,t.bucket,'UTC')::text END b,
            CASE $4 WHEN 'user' THEN user_id::text WHEN 'grant' THEN grant_id::text WHEN 'account' THEN account_id::text
              WHEN 'group' THEN group_id::text WHEN 'model' THEN model WHEN 'error' THEN outcome
              WHEN 'matrix' THEN group_id::text||'/'||model WHEN 'latency' THEN latency::text ELSE 'all' END d,
            requests,outcome,units,billed,max_ms
          FROM traffic_minutes t CROSS JOIN ops_policy p
          JOIN users u ON u.id=$8 AND u.revision=$9 AND u.enabled
          WHERE bucket>=$1 AND bucket<$2 AND source=$5 AND ($6::bigint IS NULL OR t.group_id=$6)
            AND ($7 OR ((CASE WHEN source='active' THEN p.active ELSE p.passive END) AND model<>ALL(p.hidden_models)))
            AND ($10 OR (CASE WHEN $11 THEN EXISTS(SELECT FROM batch_groups bg WHERE bg.subject=u.id AND bg.revision=u.revision AND bg.group_id=t.group_id)
                  ELSE t.user_id=u.id END))
            AND (cardinality($12::bigint[])=0 OR user_id=ANY($12)) AND (cardinality($13::bigint[])=0 OR grant_id=ANY($13)))
          SELECT b bucket,d dimension,sum(requests)::bigint requests,coalesce(sum(requests) FILTER(WHERE outcome<>'ok'),0)::bigint errors,
             sum(units)::text units,sum(billed)::text billed,max(max_ms) max_ms FROM selected GROUP BY b,d ORDER BY b DESC,sum(requests) DESC,d LIMIT 1000")
          .bind(q.start).bind(q.end).bind(q.interval).bind(q.dimension).bind(q.source).bind(q.group.map(GroupId::get)).bind(q.raw)
          .bind(actor.id).bind(actor.revision).bind(global).bind(scoped).bind(q.users.into_iter().map(UserId::get).collect::<Vec<_>>())
          .bind(q.grants.into_iter().map(GrantId::get).collect::<Vec<_>>())
          .fetch_all(&self.ordinary).await?.into_iter().map(Into::into).collect())
    }
}

impl PgTelemetry {
    pub async fn record_ingress(&self, counts: [i64; 4]) -> Result<()> {
        sqlx::query(
            "INSERT INTO ingress_minutes VALUES(date_trunc('minute',now()),$1,$2,$3,$4)
           ON CONFLICT(bucket) DO UPDATE SET
           unauthorized=ingress_minutes.unauthorized+excluded.unauthorized,
           forbidden=ingress_minutes.forbidden+excluded.forbidden,
           throttled=ingress_minutes.throttled+excluded.throttled,
           other=ingress_minutes.other+excluded.other",
        )
        .bind(counts[0])
        .bind(counts[1])
        .bind(counts[2])
        .bind(counts[3])
        .execute(&self.ordinary)
        .await?;
        Ok(())
    }

    pub async fn expired_ingress(&self, apply: bool) -> Result<i64> {
        let prefix = if apply { "DELETE" } else { "SELECT count(*)" };
        let statement = format!(
            "{prefix} FROM ingress_minutes WHERE bucket+interval '1 minute'
            <= now()-(SELECT make_interval(days=>retention_days) FROM ops_policy)"
        );
        if !apply {
            return Ok(sqlx::query_scalar(&statement)
                .fetch_one(&self.ordinary)
                .await?);
        }
        let mut tx = self.ordinary.begin().await?;
        let rows = sqlx::query(&statement)
            .execute(&mut *tx)
            .await?
            .rows_affected() as i64;
        tx.commit().await?;
        Ok(rows)
    }

    pub async fn maintain_minutes(&self) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        if !sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_xact_lock(829146)")
            .fetch_one(&mut *tx)
            .await?
        {
            return Ok(());
        }
        sqlx::query("DELETE FROM dirty_minutes WHERE bucket<now()-(SELECT make_interval(days=>retention_days) FROM ops_policy)")
            .execute(&mut *tx).await?;
        let minutes:Vec<Time>=sqlx::query_scalar("DELETE FROM dirty_minutes WHERE bucket IN
           (SELECT bucket FROM dirty_minutes WHERE bucket<date_trunc('minute',now()) ORDER BY bucket DESC LIMIT 30)
           RETURNING bucket").fetch_all(&mut *tx).await?;
        for minute in minutes {
            sqlx::query("SELECT replace_minute($1)")
                .bind(minute)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgTelemetry {
    pub(super) ordinary: PgPool,
}

impl PgTelemetry {
    pub async fn save_ops(&self, write: AuthenticatedWrite, expected: Option<i64>, policy: OpsPolicy) -> Result<i64> {
        let cmd = Command::authenticated(write, command::OPERATIONS, None);
        if !policy.valid() {
            return Err(Error::Invalid);
        }
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE ops_policy SET active=$1,passive=$2,retention_days=$3,slow_ms=$4,hidden_models=$5,revision=revision+1
              WHERE revision=$6 RETURNING revision")
              .bind(policy.active).bind(policy.passive).bind(policy.retention_days).bind(policy.slow_ms)
              .bind(policy.hidden_models).bind(expected).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
        }
        w.commit().await
    }

    pub async fn rebuild_minutes(
        &self,
        write: AuthenticatedWrite,
        from: Time,
        to: Time,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "analytics", None);
        if from >= to || to - from > chrono::Duration::days(1) {
            return Err(Error::Invalid);
        }
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT 1 FROM ops_policy WHERE $1::timestamptz>=now()-make_interval(days=>retention_days)
             AND $2::timestamptz<=date_trunc('minute',now()) AND $1=date_trunc('minute',$1) AND $2=date_trunc('minute',$2) FOR SHARE")
              .bind(from).bind(to).fetch_optional(&mut *w.tx).await?.ok_or(Error::Denied)?;
            sqlx::query("INSERT INTO dirty_minutes SELECT generate_series($1::timestamptz,$2::timestamptz-interval '1 minute',interval '1 minute') ON CONFLICT DO NOTHING")
             .bind(from).bind(to).execute(&mut *w.tx).await?;
        }
        w.commit().await
    }

    pub async fn clean_usage(
        &self,
        write: AuthenticatedWrite,
        cleanup: CleanupChange,
    ) -> Result<i64> {
        let job = match cleanup {
            CleanupChange::Schedule(_) => None,
            CleanupChange::Cancel(job) => Some(job),
        };
        let cmd = Command::authenticated(write, command::OPERATIONS, job);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            if let CleanupChange::Schedule(edge) = cleanup {
                sqlx::query(
                    "INSERT INTO cleanup_tasks(id,actor,cutoff) SELECT $1,$2,$3 FROM ops_policy
                 WHERE $3<=now()-make_interval(days=>retention_days) RETURNING id",
                )
                .bind(w.id)
                .bind(w.command.actor)
                .bind(edge)
                .fetch_optional(&mut *w.tx)
                .await?
                .ok_or(Error::Denied)?;
            } else {
                sqlx::query("UPDATE cleanup_tasks SET status='cancelled' WHERE id=$1 AND status IN ('pending','running') RETURNING id")
                 .bind(w.id).fetch_optional(&mut *w.tx).await?.ok_or(Error::Conflict)?;
            }
        }
        w.commit().await
    }
}


impl application::operations::Traffic for PgTrafficReports {
    async fn traffic_buckets(&self, actor: &Actor, filter: TrafficFilter<'_>) -> std::result::Result<Vec<TrafficBucket>, Failure> {
        Ok(PgTrafficReports::traffic_buckets(self, actor, filter).await?)
    }
}

impl application::operations::Settings for PgOperations {
    async fn log_level(&self) -> std::result::Result<LogLevel, Failure> {
        Ok(PgOperations::log_level(self).await?)
    }

    async fn backup_status(&self) -> std::result::Result<BackupStatus, Failure> {
        Ok(PgOperations::backup_status(self).await?)
    }

    async fn ops_policy(&self) -> std::result::Result<OpsPolicy, Failure> {
        Ok(PgOperations::ops_policy(self).await?)
    }

    async fn cleanup_preview(&self, cutoff: Time) -> std::result::Result<CleanupPreview, Failure> {
        Ok(PgOperations::cleanup_preview(self, cutoff).await?)
    }

    async fn cleanup_tasks(&self) -> std::result::Result<Vec<Cleanup>, Failure> {
        Ok(PgOperations::cleanup_tasks(self).await?)
    }
}

impl application::operations::Telemetry for PgTelemetry {
    async fn save_ops(&self, write: AuthenticatedWrite, expected: Option<i64>, policy: OpsPolicy) -> std::result::Result<i64, Failure> {
        Ok(PgTelemetry::save_ops(self, write, expected, policy).await?)
    }

    async fn rebuild_minutes(&self, write: AuthenticatedWrite, from: Time, to: Time) -> std::result::Result<i64, Failure> {
        Ok(PgTelemetry::rebuild_minutes(self, write, from, to).await?)
    }

    async fn clean_usage(&self, write: AuthenticatedWrite, change: CleanupChange) -> std::result::Result<i64, Failure> {
        Ok(PgTelemetry::clean_usage(self, write, change).await?)
    }
}
