use super::*;
use core_types::GroupId;

use application::{
    monitoring::{Capacity, Distribution, Event, Events, Load, Reports, Sample, Settings},
    write::Failure,
};

/// Read-only administrative metrics. A missing group selects the whole fleet.
///
/// ```compile_fail,E0308
/// async fn wrong_scope(metrics: &storage::PgMonitoring, user: core_types::UserId) {
///     use application::monitoring::Capacity;
///     metrics.load(Some(user), &[]).await.unwrap();
/// }
/// ```
///
/// ```compile_fail,E0599
/// async fn write(metrics: &storage::PgMonitoring, cmd: application::write::AuthenticatedWrite) {
///     metrics.disable_rule(cmd, 1).await.unwrap();
/// }
/// ```
#[derive(Clone)]
pub struct PgMonitoring {
    pub(super) ordinary: PgPool,
}

impl Capacity for PgMonitoring {
    async fn load(
        &self,
        group: Option<GroupId>,
        realtime: &[(String, String)],
    ) -> std::result::Result<Load, Failure> {
        let (providers, models): (Vec<_>, Vec<_>) = realtime.iter().cloned().unzip();
        let (live_capacity, active, capacity, healthy, accounts, users, qps) =
            sqlx::query_as("WITH live AS (
           SELECT DISTINCT capacity_owner(r.id) owner,r.ceiling FROM inference_routes r
           JOIN unnest($2::text[],$3::text[]) enabled(provider,model) USING(provider,model)
           JOIN prices p USING(group_id,model)
           WHERE ($1=0 OR r.group_id=$1) AND p.dimension='realtime_audio'
             AND p.starts_at<=now() AND now()<p.ends_at
             AND (r.platform<>'grok' OR EXISTS(SELECT FROM grok_access x
               WHERE x.account_id=capacity_owner(r.id) AND x.authorization_generation=r.generation AND x.media)))
           SELECT (SELECT coalesce(sum(ceiling),0)::bigint FROM live) live_capacity,
           coalesce(f.active,0) active,coalesce(f.capacity,0) capacity,
           coalesce(f.healthy,0) healthy,coalesce(f.accounts,0) accounts,
           (SELECT count(DISTINCT user_id) FROM calls WHERE state='running' AND ($1=0 OR group_id=$1)) users,
           (SELECT count(*)::float8/60 FROM calls WHERE created_at>now()-interval '1 minute' AND ($1=0 OR group_id=$1)) qps
           FROM (SELECT 0::bigint group_id UNION ALL SELECT id FROM groups) scope
           LEFT JOIN fleet_capacity f USING(group_id) WHERE scope.group_id=$1")
            .bind(group.map_or(0, GroupId::get)).bind(providers).bind(models).fetch_one(&self.ordinary).await.map_err(Error::from)?;
        Ok(Load {
            live_capacity,
            active,
            capacity,
            healthy,
            accounts,
            users,
            qps,
        })
    }
}

impl Reports for PgMonitoring {
    async fn samples(&self, group: Option<GroupId>) -> std::result::Result<Vec<Sample>, Failure> {
        let rows = sqlx::query_as("SELECT bucket,active,capacity,healthy,accounts FROM capacity_samples WHERE group_id=$1 AND bucket>=now()-interval '24 hours' ORDER BY bucket DESC LIMIT 288")
            .bind(group.map_or(0, GroupId::get)).fetch_all(&self.ordinary).await.map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(|(bucket, active, capacity, healthy, accounts)| Sample {
                bucket,
                active,
                capacity,
                healthy,
                accounts,
            })
            .collect())
    }
    async fn distribution(
        &self,
        group: Option<GroupId>,
    ) -> std::result::Result<Vec<Distribution>, Failure> {
        let rows = sqlx::query_as("WITH points AS (
            SELECT ch.platform,c.id,c.model,c.state,c.dimension,c.units,
            extract(epoch FROM a.finished_at-c.created_at)*1000 ms,o.cache_written,
            (SELECT sum(cost) FROM attempts WHERE call_id=c.id) cost
            FROM calls c JOIN channels ch ON ch.group_id=c.group_id JOIN attempts a ON a.call_id=c.id AND a.ordinal=c.generation
            LEFT JOIN observations o ON o.attempt_id=a.id AND o.evidence_no=1 AND o.dimension='tokens'
            WHERE ($1=0 OR c.group_id=$1) AND c.created_at>=now()-interval '24 hours')
            SELECT platform,model,count(*) requests,count(*) FILTER(WHERE state IN ('review','released')) failed,
              count(*) FILTER(WHERE ms<100) under_100,count(*) FILTER(WHERE ms>=100 AND ms<500) under_500,
              count(*) FILTER(WHERE ms>=500 AND ms<2000) under_2000,count(*) FILTER(WHERE ms>=2000) longer,
              count(*) FILTER(WHERE ms IS NULL) pending,sum(units) FILTER(WHERE dimension='total_tokens')::bigint tokens,
              sum(cost)::text cost,sum(cache_written)::bigint writes
            FROM points GROUP BY platform,model ORDER BY requests DESC,platform,model LIMIT 100")
           .bind(group.map_or(0, GroupId::get)).fetch_all(&self.ordinary).await.map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    platform,
                    model,
                    requests,
                    failed,
                    under_100,
                    under_500,
                    under_2000,
                    longer,
                    pending,
                    tokens,
                    cost,
                    writes,
                )| Distribution {
                    platform,
                    model,
                    requests,
                    failed,
                    under_100,
                    under_500,
                    under_2000,
                    longer,
                    pending,
                    tokens,
                    cost,
                    writes,
                },
            )
            .collect())
    }
    async fn system_events(
        &self,
        source: Option<String>,
        before: Option<Time>,
    ) -> std::result::Result<Events, Failure> {
        let last_sample = sqlx::query_scalar("SELECT max(bucket) FROM capacity_samples")
            .fetch_one(&self.ordinary)
            .await
            .map_err(Error::from)?;
        let rows=sqlx::query_as("SELECT * FROM (
          SELECT observed_at AS at,'gateway' AS source,cause AS event,call_id AS resource FROM gateway_errors
          UNION ALL SELECT sampled_at,'probe',status,account_id FROM probe_samples
          UNION ALL SELECT created_at,'maintenance',action,subject FROM audit WHERE action='telemetry_expired'
        ) e WHERE ($1::text IS NULL OR source=$1) AND at<coalesce($2,clock_timestamp())
          ORDER BY at DESC,source,resource DESC LIMIT 100").bind(source).bind(before).fetch_all(&self.ordinary).await.map_err(Error::from)?;
        let items = rows
            .into_iter()
            .map(|(at, source, event, resource)| Event {
                at,
                source,
                event,
                resource,
            })
            .collect();
        Ok(Events { last_sample, items })
    }
}

#[derive(Clone)]
pub struct PgMetrics {
    pub(super) ordinary: PgPool,
}

impl Settings for PgMetrics {
    async fn disable_rule(
        &self,
        write: AuthenticatedWrite,
        rule: i64,
        expected: i64,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "remove_alert", Some(rule));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE alert_rules SET enabled=false,revision=revision+1 WHERE enabled AND id=$1 AND revision=$2 RETURNING id")
                .bind(w.id).bind(expected).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(())
    }

    async fn show_failures(
        &self,
        write: AuthenticatedWrite,
        show: bool,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "error_visibility", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE installation SET show_failures=$1")
                .bind(show)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
        }
        w.commit().await?;
        Ok(())
    }
}
