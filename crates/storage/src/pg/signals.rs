use super::*;
use core_types::{CallId, GrantId, GroupId, UserId};

#[derive(sqlx::FromRow)]
pub struct Signal {
    pub id: i64,
    pub kind: String,
    pub resource_id: i64,
    pub created_at: Time,
}
#[derive(sqlx::FromRow)]
pub struct Fault {
    pub call_id: i64,
    pub user_id: i64,
    pub grant_id: i64,
    pub group_id: i64,
    pub cause: String,
    pub duration_ms: i32,
    pub observed_at: Time,
    pub resolved_at: Option<Time>,
}
#[derive(sqlx::FromRow)]
pub struct Rule {
    pub id: i64,
    pub group_id: i64,
    pub threshold: i32,
    pub muted_until: Option<Time>,
    pub revision: i64,
}
#[derive(sqlx::FromRow)]
pub struct Alert {
    pub id: i64,
    pub rule_id: i64,
    pub group_id: i64,
    pub bucket: Time,
    pub failures: i64,
    pub resolved_at: Option<Time>,
}
#[derive(sqlx::FromRow)]
pub struct Traffic {
    pub hour: Time,
    pub requests: i64,
    pub failed: i64,
    pub p50_ms: Option<i64>,
    pub p95_ms: Option<i64>,
    pub p99_ms: Option<i64>,
}
#[derive(sqlx::FromRow)]
pub struct Recent {
    pub call_id: i64,
    pub user_id: i64,
    pub grant_id: i64,
    pub model: String,
    pub state: String,
    pub created_at: Time,
    pub amount: Option<String>,
    pub attempts: i64,
    pub total: i64,
    pub charged: String,
}
#[derive(sqlx::FromRow)]
pub struct Availability {
    pub group_id: i64,
    pub at: Time,
    pub healthy: i64,
    pub failed: i64,
    pub unknown: i64,
}

#[derive(Clone)]
pub struct PgUserSignals {
    pub(super) ordinary: PgPool,
}

impl PgUserSignals {
    pub async fn signals(&self, user: UserId) -> Result<Vec<Signal>> {
        Ok(
            sqlx::query_as("SELECT * FROM inbox WHERE owner_id=$1 ORDER BY id DESC LIMIT 100")
                .bind(user.get())
                .fetch_all(&self.ordinary)
                .await?,
        )
    }
    pub async fn availability(&self, actor: &access::Actor) -> Result<Vec<Availability>> {
        Ok(sqlx::query_as("WITH last AS (
            SELECT DISTINCT ON (ag.group_id,s.account_id,date_trunc('hour',s.sampled_at)) ag.group_id,s.sampled_at,s.status
            FROM probe_samples s JOIN account_groups ag USING(account_id) JOIN accounts a ON a.id=s.account_id
            WHERE a.enabled AND ag.group_id=ANY($1) AND s.sampled_at>=now()-interval '24 hours'
            ORDER BY ag.group_id,s.account_id,date_trunc('hour',s.sampled_at),s.sampled_at DESC
        ) SELECT group_id,max(sampled_at) AS at,count(*) FILTER(WHERE status='healthy') healthy,
            count(*) FILTER(WHERE status IN ('denied','revoked','limited')) failed,
            count(*) FILTER(WHERE status='unavailable') AS unknown
            FROM last GROUP BY group_id,date_trunc('hour',sampled_at) ORDER BY at DESC LIMIT 500")
            .bind(&actor.groups).fetch_all(&self.ordinary).await?)
    }
}

impl PgMonitoring {
    pub async fn traffic(
        &self,
        group: Option<GroupId>,
        user: Option<UserId>,
        grant: Option<GrantId>,
    ) -> Result<(Vec<Traffic>, Vec<Recent>, Vec<Fault>)> {
        let group = group.map(GroupId::get);
        let user = user.map(UserId::get);
        let grant = grant.map(GrantId::get);
        let mut tx = self.ordinary.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await?;
        let recent=sqlx::query_as("SELECT id call_id,user_id,grant_id,model,state,created_at,amount::text,generation attempts,
                count(*) OVER() total,coalesce(sum(amount) OVER(),0)::text charged
            FROM calls WHERE created_at>=now()-interval '24 hours' AND ($1::bigint IS NULL OR group_id=$1)
                AND ($2::bigint IS NULL OR user_id=$2) AND ($3::bigint IS NULL OR grant_id=$3)
            ORDER BY created_at DESC,id DESC LIMIT 100")
            .bind(group).bind(user).bind(grant).fetch_all(&mut *tx).await?;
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
            .bind(group).bind(user).bind(grant).fetch_all(&mut *tx).await?;
        let faults=sqlx::query_as("SELECT * FROM gateway_errors WHERE ($1::bigint IS NULL OR group_id=$1)
            AND ($2::bigint IS NULL OR user_id=$2) AND ($3::bigint IS NULL OR grant_id=$3) AND observed_at>=now()-interval '24 hours'
            ORDER BY observed_at DESC LIMIT 100")
            .bind(group).bind(user).bind(grant).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok((traffic, recent, faults))
    }
    pub async fn alerts(&self) -> Result<(Vec<Rule>, Vec<Alert>)> {
        let rules = sqlx::query_as("SELECT * FROM alert_rules WHERE enabled ORDER BY id")
            .fetch_all(&self.ordinary)
            .await?;
        let events=sqlx::query_as("SELECT e.*,r.group_id FROM alert_events e JOIN alert_rules r ON r.id=e.rule_id ORDER BY e.bucket DESC,e.id DESC LIMIT 100")
            .fetch_all(&self.ordinary).await?;
        Ok((rules, events))
    }
}

impl PgSignals {
    pub async fn maintain_signals(&self) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        if !sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_xact_lock(829145)")
            .fetch_one(&mut *tx)
            .await?
        {
            return Ok(());
        }
        sqlx::query("INSERT INTO capacity_samples SELECT date_bin('5 min',now(),'epoch'),f.* FROM fleet_capacity f ON CONFLICT DO NOTHING").execute(&mut *tx).await?;
        sqlx::query("DELETE FROM capacity_samples WHERE bucket<now()-interval '7 days'")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO alert_events(rule_id,bucket,failures)
            SELECT r.id,date_bin('5 min',e.observed_at,'epoch'),count(*)
            FROM alert_rules r JOIN gateway_errors e ON e.group_id=r.group_id
            WHERE r.enabled AND (r.muted_until IS NULL OR r.muted_until<=e.observed_at)
              AND e.observed_at>=date_bin('5 min',now(),'epoch')-interval '5 minutes'
            GROUP BY r.id,date_bin('5 min',e.observed_at,'epoch') HAVING count(*)>=r.threshold
            ON CONFLICT(rule_id,bucket) DO UPDATE SET failures=excluded.failures WHERE alert_events.failures<excluded.failures")
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO inbox(owner_id,kind,resource_id,bucket)
            SELECT user_id,'subscription_ending',id,valid_until FROM subscriptions WHERE revoked_at IS NULL AND valid_until BETWEEN now() AND now()+make_interval(days=>$1)
            UNION ALL SELECT u.id,'quota_low',s.account_id,date_trunc('day',now(),'UTC') FROM users u CROSS JOIN
            (SELECT DISTINCT ON(account_id) account_id,remaining,resets_at FROM probe_samples
              WHERE sampled_at>now()-interval '10 minutes' ORDER BY account_id,id DESC) s
            WHERE u.admin AND u.enabled AND s.remaining<=$2 AND (s.resets_at IS NULL OR s.resets_at>now())
            ON CONFLICT DO NOTHING").bind(application::notifications::SUBSCRIPTION_NOTICE_DAYS).bind(application::notifications::QUOTA_LOW_REMAINING).execute(&mut *tx).await?;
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

#[derive(sqlx::FromRow)]
pub struct UserFailure {
    pub call_id: i64,
    pub observed_at: Time,
    pub duration_ms: i32,
    pub category: String,
}

impl PgUserSignals {
    /// The user projection never selects account identifiers, policies or provider causes.
    pub async fn user_failures(
        &self,
        owner: UserId,
        call: Option<CallId>,
    ) -> Result<Vec<UserFailure>> {
        Ok(sqlx::query_as(
            "SELECT call_id,observed_at,duration_ms,
                CASE cause WHEN 'deadline' THEN 'timeout' WHEN 'delivery' THEN 'interrupted'
                    WHEN 'admission' THEN 'rejected' ELSE 'unavailable' END category
            FROM gateway_errors WHERE user_id=$1 AND (SELECT show_failures FROM installation) AND ($2::bigint IS NULL OR call_id=$2) AND observed_at>=now()-interval '24 hours'
            ORDER BY observed_at DESC,call_id DESC LIMIT 50",
        )
        .bind(owner.get()).bind(call.map(CallId::get))
        .fetch_all(&self.ordinary)
        .await?)
    }
}

#[derive(Clone)]
pub struct PgSignals {
    pub(super) ordinary: PgPool,
}

impl PgSignals {
    pub async fn set_rule(&self, write: AuthenticatedWrite, rule: Rule) -> Result<i64> {
        let target = Some(rule.id).filter(|id| *id != 0);
        let cmd = Command::authenticated(write, "alert_rule", target);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            if target.is_some() {
                sqlx::query(
                    "UPDATE alert_rules SET threshold=$3,muted_until=$4,revision=revision+1
                    WHERE id=$1 AND group_id=$2 AND revision=$5 AND enabled RETURNING id",
                )
                .bind(w.id)
                .bind(rule.group_id)
                .bind(rule.threshold)
                .bind(rule.muted_until)
                .bind(rule.revision)
                .fetch_optional(&mut *w.tx)
                .await?
                .ok_or(Error::Stale)?;
            } else {
                sqlx::query("INSERT INTO alert_rules(id,group_id,threshold,muted_until) VALUES($1,$2,$3,$4)")
                    .bind(w.id).bind(rule.group_id).bind(rule.threshold).bind(rule.muted_until).execute(&mut *w.tx).await?;
            }
        }
        w.commit().await
    }

    pub async fn acknowledge(
        &self,
        write: AuthenticatedWrite,
        subject: i64,
        action: AlertAction,
    ) -> Result<()> {
        let (action, sql) = action.command();
        let cmd = Command::authenticated(write, action, Some(subject));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(sql).bind(w.id).fetch_one(&mut *w.tx).await?;
        }
        w.commit().await?;
        Ok(())
    }
}

pub enum AlertAction {
    ResolveAlert,
    ResolveError,
    DeleteRule,
}

impl AlertAction {
    fn command(&self) -> (&'static str, &'static str) {
        match self {
            Self::ResolveAlert => (
                "resolve_alert",
                "UPDATE alert_events SET resolved_at=coalesce(resolved_at,now()) WHERE id=$1 RETURNING id",
            ),
            Self::ResolveError => (
                "resolve_error",
                "UPDATE gateway_errors SET resolved_at=coalesce(resolved_at,now()) WHERE call_id=$1 RETURNING call_id",
            ),
            Self::DeleteRule => (
                "delete_rule",
                "UPDATE alert_rules SET enabled=false,revision=revision+1 WHERE id=$1 RETURNING id",
            ),
        }
    }
}
