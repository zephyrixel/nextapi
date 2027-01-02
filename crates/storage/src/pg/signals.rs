use super::*;
use core_types::{CallId, GrantId, GroupId, UserId};
use sqlx::Row;

use application::{
    notifications::{self, inbox},
    signals::{
        self, Alert, AlertAction, AlertCommands, AlertReport, Availability, Fault, Monitoring,
        Notice, Recent, Rule, RuleChange, Signal, Traffic, TrafficReport, UserFailure, UserSignals,
    },
    write::Failure,
};

#[derive(Clone)]
pub struct PgUserSignals {
    pub(super) ordinary: PgPool,
}

impl UserSignals for PgUserSignals {
    async fn notices(&self, owner: UserId) -> std::result::Result<Vec<Notice>, Failure> {
        Ok(sqlx::query("SELECT id,call_id,kind,created_at FROM notices WHERE owner_id=$1 ORDER BY id DESC LIMIT 100")
            .bind(owner.get())
            .try_map(|row| Ok(Notice {
                id: row.try_get("id")?,
                call_id: row.try_get("call_id")?,
                kind: row.try_get("kind")?,
                created_at: row.try_get("created_at")?,
            }))
            .fetch_all(&self.ordinary).await.map_err(Error::from)?)
    }

    async fn signals(&self, user: UserId) -> std::result::Result<Vec<Signal>, Failure> {
        Ok(sqlx::query("SELECT id,kind,resource_id,created_at FROM inbox WHERE owner_id=$1 ORDER BY id DESC LIMIT 100")
            .bind(user.get())
            .try_map(|row| Ok(Signal {
                id: row.try_get("id")?,
                kind: row.try_get("kind")?,
                resource_id: row.try_get("resource_id")?,
                created_at: row.try_get("created_at")?,
            }))
            .fetch_all(&self.ordinary).await.map_err(Error::from)?)
    }

    async fn availability(
        &self,
        actor: &access::Actor,
    ) -> std::result::Result<Vec<Availability>, Failure> {
        let rows = sqlx::query_as("WITH last AS (
            SELECT DISTINCT ON (ag.group_id,s.account_id,date_trunc('hour',s.sampled_at)) ag.group_id,s.sampled_at,s.status
            FROM probe_samples s JOIN account_groups ag USING(account_id) JOIN accounts a ON a.id=s.account_id
            WHERE a.enabled AND ag.group_id=ANY($1) AND s.sampled_at>=now()-interval '24 hours'
            ORDER BY ag.group_id,s.account_id,date_trunc('hour',s.sampled_at),s.sampled_at DESC
        ) SELECT group_id,max(sampled_at) AS at,count(*) FILTER(WHERE status='healthy') healthy,
            count(*) FILTER(WHERE status IN ('denied','revoked','limited')) failed,
            count(*) FILTER(WHERE status='unavailable') AS unknown
            FROM last GROUP BY group_id,date_trunc('hour',sampled_at) ORDER BY at DESC LIMIT 500")
            .bind(&actor.groups).fetch_all(&self.ordinary).await.map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(|(group_id, at, healthy, failed, unknown)| Availability {
                group_id,
                at,
                healthy,
                failed,
                unknown,
            })
            .collect())
    }

    /// The user projection never selects account identifiers, policies or provider causes.
    async fn user_failures(
        &self,
        owner: UserId,
        call: Option<CallId>,
    ) -> std::result::Result<Vec<UserFailure>, Failure> {
        let rows = sqlx::query_as(
            "SELECT call_id,observed_at,duration_ms,
                CASE cause WHEN 'deadline' THEN 'timeout' WHEN 'delivery' THEN 'interrupted'
                    WHEN 'admission' THEN 'rejected' ELSE 'unavailable' END category
            FROM gateway_errors WHERE user_id=$1 AND (SELECT show_failures FROM installation) AND ($2::bigint IS NULL OR call_id=$2) AND observed_at>=now()-interval '24 hours'
            ORDER BY observed_at DESC,call_id DESC LIMIT 50",
        )
        .bind(owner.get()).bind(call.map(CallId::get))
        .fetch_all(&self.ordinary)
        .await.map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(
                |(call_id, observed_at, duration_ms, category)| UserFailure {
                    call_id,
                    observed_at,
                    duration_ms,
                    category,
                },
            )
            .collect())
    }
}

impl Monitoring for PgMonitoring {
    async fn traffic(
        &self,
        group: Option<GroupId>,
        user: Option<UserId>,
        grant: Option<GrantId>,
    ) -> std::result::Result<TrafficReport, Failure> {
        let group = group.map(GroupId::get);
        let user = user.map(UserId::get);
        let grant = grant.map(GrantId::get);
        let mut tx = super::connections::read_snapshot(&self.ordinary).await?;
        let recent=sqlx::query_as::<_, (i64, i64, i64, String, String, Time, Option<String>, i64, i64, String)>("SELECT id call_id,user_id,grant_id,model,state,created_at,amount::text,generation attempts,
                count(*) OVER() total,coalesce(sum(amount) OVER(),0)::text charged
            FROM calls WHERE created_at>=now()-interval '24 hours' AND ($1::bigint IS NULL OR group_id=$1)
                AND ($2::bigint IS NULL OR user_id=$2) AND ($3::bigint IS NULL OR grant_id=$3)
            ORDER BY created_at DESC,id DESC LIMIT 100")
            .bind(group).bind(user).bind(grant).fetch_all(&mut *tx).await.map_err(Error::from)?;
        let traffic=sqlx::query_as("WITH points AS (
            SELECT date_trunc('hour',c.created_at) AS hour,c.state,
                (extract(epoch FROM (a.finished_at-c.created_at))*1000)::bigint ms
            FROM calls c JOIN attempts a ON a.call_id=c.id AND a.ordinal=c.generation
            WHERE c.created_at>=now()-interval '24 hours' AND ($1::bigint IS NULL OR c.group_id=$1)
                AND ($2::bigint IS NULL OR c.user_id=$2) AND ($3::bigint IS NULL OR c.grant_id=$3)
        ) SELECT hour,count(*) requests,count(*) FILTER(WHERE state IN ('review','released')) failed,
            percentile_disc(0.5) WITHIN GROUP(ORDER BY ms) p50_ms,
            percentile_disc(0.95) WITHIN GROUP(ORDER BY ms) p95_ms,
            percentile_disc(0.99) WITHIN GROUP(ORDER BY ms) p99_ms FROM points GROUP BY hour ORDER BY hour DESC")
            .bind(group).bind(user).bind(grant).fetch_all(&mut *tx).await.map_err(Error::from)?;
        let faults=sqlx::query_as("SELECT call_id,user_id,grant_id,group_id,cause,duration_ms,observed_at,resolved_at FROM gateway_errors WHERE ($1::bigint IS NULL OR group_id=$1)
            AND ($2::bigint IS NULL OR user_id=$2) AND ($3::bigint IS NULL OR grant_id=$3) AND observed_at>=now()-interval '24 hours'
            ORDER BY observed_at DESC LIMIT 100")
            .bind(group).bind(user).bind(grant).fetch_all(&mut *tx).await.map_err(Error::from)?;
        tx.commit().await.map_err(Error::from)?;
        let (total, charged) = recent
            .first()
            .map_or((0, "0".to_owned()), |row| (row.8, row.9.clone()));
        let calls = recent
            .into_iter()
            .map(
                |(call_id, user_id, grant_id, model, state, created_at, amount, attempts, _, _)| {
                    Recent {
                        call_id,
                        user_id,
                        grant_id,
                        model,
                        state,
                        created_at,
                        amount,
                        attempts,
                    }
                },
            )
            .collect();
        let hours = traffic
            .into_iter()
            .map(|(hour, requests, failed, p50_ms, p95_ms, p99_ms)| Traffic {
                hour,
                requests,
                failed,
                p50_ms,
                p95_ms,
                p99_ms,
            })
            .collect();
        let faults = faults
            .into_iter()
            .map(
                |(
                    call_id,
                    user_id,
                    grant_id,
                    group_id,
                    cause,
                    duration_ms,
                    observed_at,
                    resolved_at,
                )| Fault {
                    call_id,
                    user_id,
                    grant_id,
                    group_id,
                    cause,
                    duration_ms,
                    observed_at,
                    resolved_at,
                },
            )
            .collect();
        Ok(TrafficReport {
            hours,
            calls,
            faults,
            total,
            charged,
        })
    }
    async fn alerts(&self) -> std::result::Result<AlertReport, Failure> {
        let rules = sqlx::query_as("SELECT id,group_id,threshold,muted_until,revision FROM alert_rules WHERE enabled ORDER BY id")
            .fetch_all(&self.ordinary)
            .await.map_err(Error::from)?;
        let events=sqlx::query_as("SELECT e.id,e.rule_id,r.group_id,e.bucket,e.failures,e.resolved_at FROM alert_events e JOIN alert_rules r ON r.id=e.rule_id ORDER BY e.bucket DESC,e.id DESC LIMIT 100")
            .fetch_all(&self.ordinary).await.map_err(Error::from)?;
        let rules = rules
            .into_iter()
            .map(|(id, group_id, threshold, muted_until, revision)| Rule {
                id,
                group_id,
                threshold,
                muted_until,
                revision,
            })
            .collect();
        let events = events
            .into_iter()
            .map(
                |(id, rule_id, group_id, bucket, failures, resolved_at)| Alert {
                    id,
                    rule_id,
                    group_id,
                    bucket,
                    failures,
                    resolved_at,
                },
            )
            .collect();
        Ok(AlertReport { rules, events })
    }
}

impl PgSignals {
    pub async fn maintain_signals(&self) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        let (locked, now): (bool, Time) =
            sqlx::query_as("SELECT pg_try_advisory_xact_lock(829145),now()")
                .fetch_one(&mut *tx)
                .await?;
        if !locked {
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO capacity_samples SELECT date_bin(make_interval(mins=>$1),now(),'epoch'),f.*
             FROM fleet_capacity f ON CONFLICT DO NOTHING",
        ).bind(signals::BUCKET_MINUTES).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM capacity_samples WHERE bucket<now()-make_interval(days=>$1)")
            .bind(signals::CAPACITY_RETENTION_DAYS)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "WITH period AS (SELECT make_interval(mins=>$1) AS width)
             INSERT INTO alert_events(rule_id,bucket,failures)
             SELECT r.id,date_bin(p.width,e.observed_at,'epoch'),count(*)
             FROM alert_rules r JOIN gateway_errors e ON e.group_id=r.group_id CROSS JOIN period p
             WHERE r.enabled AND (r.muted_until IS NULL OR r.muted_until<=e.observed_at)
               AND e.observed_at>=date_bin(p.width,now(),'epoch')-p.width
             GROUP BY r.id,2 HAVING count(*)>=r.threshold
             ON CONFLICT(rule_id,bucket) DO UPDATE SET failures=excluded.failures
             WHERE alert_events.failures<excluded.failures",
        )
        .bind(signals::BUCKET_MINUTES)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO inbox(owner_id,kind,resource_id,bucket)
             SELECT user_id,$1,id,valid_until FROM subscriptions
             WHERE revoked_at IS NULL AND valid_until BETWEEN now() AND now()+make_interval(days=>$2)
             UNION ALL
             SELECT u.owner_id,$3,s.account_id,$4 FROM notification_operators($5) u CROSS JOIN
               (SELECT DISTINCT ON(account_id) account_id,remaining,resets_at FROM probe_samples
                WHERE sampled_at>now()-make_interval(mins=>$6) ORDER BY account_id,id DESC) s
             WHERE s.remaining<=$7 AND (s.resets_at IS NULL OR s.resets_at>now())
             ON CONFLICT DO NOTHING",
        )
        .bind(inbox::SUBSCRIPTION_ENDING)
        .bind(inbox::SUBSCRIPTION_NOTICE_DAYS)
        .bind(inbox::QUOTA_LOW)
        .bind(notifications::day_start(now))
        .bind(inbox::QUOTA_SCOPE)
        .bind(inbox::QUOTA_SAMPLE_MINUTES)
        .bind(inbox::QUOTA_LOW_REMAINING)
        .execute(&mut *tx)
        .await?;
        // Publish notices and expire the source samples in the same transaction.
        sqlx::query("SELECT cleanup_page((SELECT id FROM cleanup_tasks WHERE status IN ('pending','running') ORDER BY id LIMIT 1))")
            .execute(&mut *tx).await?;
        for sql in [
            "DELETE FROM login_factors WHERE expires_at<=now()",
            "DELETE FROM authenticators WHERE pending_until<=now()",
            "DELETE FROM provider_objects WHERE call_id IN (SELECT call_id FROM provider_objects WHERE expires_at<=now() AND modifying IS NULL LIMIT 2000)",
            "DELETE FROM conversation_history WHERE call_id IN (SELECT call_id FROM conversation_history WHERE expires_at<=now() LIMIT 2000)",
        ] {
            let count = sqlx::query(sql).execute(&mut *tx).await?.rows_affected();
            if count > 0 {
                sqlx::query("INSERT INTO audit(actor,action,subject) SELECT administrator,'telemetry_expired',$1 FROM installation")
                    .bind(count as i64).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgSignals {
    pub(super) ordinary: PgPool,
}

impl AlertCommands for PgSignals {
    async fn set_rule(
        &self,
        write: AuthenticatedWrite,
        rule: RuleChange,
    ) -> std::result::Result<(), Failure> {
        let target = rule.existing.map(|(id, _)| id);
        let cmd = Command::authenticated(write, "alert_rule", target);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            if let Some((_, revision)) = rule.existing {
                sqlx::query(
                    "UPDATE alert_rules SET threshold=$3,muted_until=$4,revision=revision+1
                    WHERE id=$1 AND group_id=$2 AND revision=$5 AND enabled RETURNING id",
                )
                .bind(w.id)
                .bind(rule.group_id)
                .bind(rule.threshold)
                .bind(rule.muted_until)
                .bind(revision)
                .fetch_optional(&mut *w.tx)
                .await
                .map_err(Error::from)?
                .ok_or(Error::Stale)?;
            } else {
                sqlx::query("INSERT INTO alert_rules(id,group_id,threshold,muted_until) VALUES($1,$2,$3,$4)")
                    .bind(w.id).bind(rule.group_id).bind(rule.threshold).bind(rule.muted_until).execute(&mut *w.tx).await.map_err(Error::from)?;
            }
        }
        w.commit().await?;
        Ok(())
    }

    async fn acknowledge(
        &self,
        write: AuthenticatedWrite,
        subject: i64,
        action: AlertAction,
    ) -> std::result::Result<(), Failure> {
        let (action, sql) = alert_command(action);
        let cmd = Command::authenticated(write, action, Some(subject));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(sql)
                .bind(w.id)
                .fetch_one(&mut *w.tx)
                .await
                .map_err(Error::from)?;
        }
        w.commit().await?;
        Ok(())
    }
}

fn alert_command(action: AlertAction) -> (&'static str, &'static str) {
    match action {
        AlertAction::ResolveAlert => (
            "resolve_alert",
            "UPDATE alert_events SET resolved_at=coalesce(resolved_at,now()) WHERE id=$1 RETURNING id",
        ),
        AlertAction::ResolveError => (
            "resolve_error",
            "UPDATE gateway_errors SET resolved_at=coalesce(resolved_at,now()) WHERE call_id=$1 RETURNING call_id",
        ),
        AlertAction::DeleteRule => (
            "delete_rule",
            "UPDATE alert_rules SET enabled=false,revision=revision+1 WHERE id=$1 RETURNING id",
        ),
    }
}
