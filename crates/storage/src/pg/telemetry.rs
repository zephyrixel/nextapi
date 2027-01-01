use super::*;
use access::Actor;
use core_types::{GrantId, GroupId, UserId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(sqlx::FromRow, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OpsPolicy {
    pub revision: String,
    passive: bool,
    active: bool,
    retention_days: i32,
    slow_ms: i32,
    hidden_models: Vec<String>,
}
#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct TrafficBucket {
    bucket: String,
    dimension: String,
    requests: i64,
    errors: i64,
    units: String,
    billed: String,
    max_ms: i64,
}
pub struct TrafficFilter<'a> {
    pub start: Time,
    pub end: Time,
    pub source: &'a str,
    pub dimension: &'a str,
    pub interval: &'a str,
    pub group: Option<GroupId>,
    pub users: Vec<UserId>,
    pub grants: Vec<GrantId>,
    pub raw: bool,
}
#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct Cleanup {
    id: String,
    cutoff: String,
    status: String,
    removed: i64,
    created_at: String,
}
#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct CleanupPreview {
    buckets: i64,
    probes: i64,
    errors: i64,
}

impl PgOperations {
    pub async fn cleanup_preview(&self, cutoff: Time) -> Result<CleanupPreview> {
        sqlx::query_as("SELECT (SELECT count(*) FROM traffic_minutes WHERE bucket<$1) buckets,
           (SELECT count(*) FROM probe_samples WHERE sampled_at<$1) probes,
           (SELECT count(*) FROM gateway_errors WHERE observed_at<$1 AND resolved_at IS NOT NULL) errors
           FROM ops_policy WHERE $1<=now()-make_interval(days=>retention_days)")
           .bind(cutoff).fetch_optional(&self.ordinary).await?.ok_or(Error::Denied)
    }

    pub async fn cleanup_tasks(&self) -> Result<Vec<Cleanup>> {
        Ok(sqlx::query_as("SELECT id::text,cutoff::text,status,removed,created_at::text FROM cleanup_tasks t ORDER BY t.id DESC LIMIT 50")
         .fetch_all(&self.ordinary).await?)
    }

    pub async fn ops_policy(&self) -> Result<OpsPolicy> {
        Ok(sqlx::query_as("SELECT revision::text,active,passive,retention_days,slow_ms,hidden_models FROM ops_policy")
          .fetch_one(&self.ordinary).await?)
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
        let global = actor.require("analytics").is_ok();
        let scoped = !global && actor.require("batch").is_ok();
        if !matches!(q.source, "active" | "passive")
            || !matches!(q.interval, "minute" | "hour" | "day" | "total")
            || !matches!(
                q.dimension,
                "model"
                    | "user"
                    | "grant"
                    | "account"
                    | "group"
                    | "latency"
                    | "error"
                    | "matrix"
                    | "summary"
            )
            || q.users.len() > 100
            || q.grants.len() > 100
            || q.start >= q.end
            || q.end - q.start > chrono::Duration::days(31)
        {
            return Err(Error::Invalid);
        }
        if !global
            && (q.source == "active"
                || q.raw
                || q.dimension == "account"
                || (!scoped && (q.dimension == "user" || !q.users.is_empty())))
        {
            return Err(Error::Forbidden);
        }
        Ok(sqlx::query_as("WITH selected AS (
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
          .fetch_all(&self.ordinary).await?)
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
    pub async fn save_ops(&self, write: AuthenticatedWrite, policy: OpsPolicy) -> Result<i64> {
        let cmd = Command::authenticated(write, command::OPERATIONS, None);
        if policy.hidden_models.len() > 100
            || policy
                .hidden_models
                .iter()
                .any(|m| m.is_empty() || m.len() > 128)
        {
            return Err(Error::Invalid);
        }
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE ops_policy SET active=$1,passive=$2,retention_days=$3,slow_ms=$4,hidden_models=$5,revision=revision+1
              WHERE revision::text=$6 RETURNING revision")
              .bind(policy.active).bind(policy.passive).bind(policy.retention_days).bind(policy.slow_ms)
              .bind(policy.hidden_models).bind(policy.revision).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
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

/// Schedule a new cleanup job or cancel an existing one.
pub enum CleanupChange {
    Schedule(Time),
    Cancel(i64),
}
