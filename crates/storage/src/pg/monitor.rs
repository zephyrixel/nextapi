use super::*;
use sqlx::{Row as _, postgres::PgRow};

use pool::resources::checks::{Monitor, Sample};
use pool::resources::proxies::Egress;
fn read_probe(row: PgRow) -> sqlx::Result<Sample> {
    Ok(Sample {
        at: row.try_get("at")?,
        origin: row.try_get("origin")?,
        status: row.try_get("status")?,
        duration_ms: row.try_get("duration_ms")?,
        proxy: row.try_get("proxy")?,
        directory: row.try_get("directory")?,
        source: row.try_get("source")?,
        quota_unit: row.try_get("quota_unit")?,
        quota_value: row.try_get("quota_value")?,
        remaining: row.try_get("remaining")?,
        resets_at: row.try_get("resets_at")?,
        fresh: row.try_get("fresh")?,
    })
}

fn read_monitor(row: PgRow) -> sqlx::Result<Monitor> {
    Ok(Monitor {
        candidate_revision: row.try_get("candidate_revision")?,
        snapshot_revision: row.try_get("snapshot_revision")?,
        rebuilt_at: row.try_get("rebuilt_at")?,
        proxy: row.try_get("proxy")?,
        seconds: row.try_get("seconds")?,
        paused_until: row.try_get("paused_until")?,
        next: row.try_get("next")?,
        applied: row.try_get("applied")?,
        proposed: row.try_get("proposed")?,
        sampled: row.try_get("sampled")?,
        revision: row.try_get("revision")?,
        groups: row.try_get("groups")?,
    })
}

struct Policy<'a> {
    pub accounts: &'a control::AccountSelection,
    pub proxy: Option<&'a str>,
    pub allowed: &'a [i64],
    pub seconds: Option<i32>,
    pub paused_until: Option<Time>,
}

#[derive(Clone)]
pub struct PgAccountEgress {
    pub(super) ordinary: PgPool,
}

impl PgAccountEgress {
    pub async fn egress(&self, account: core_types::AccountId) -> Result<Egress> {
        let (proxy, groups)=sqlx::query_as("SELECT proxy_name proxy,ARRAY(SELECT group_id FROM account_groups WHERE account_id=$1) groups FROM accounts WHERE id=$1 AND enabled")
          .bind(account.get()).fetch_one(&self.ordinary).await?;
        Ok(Egress { proxy, groups })
    }
}

impl PgAccountReports {
    pub async fn monitor(&self, account: core_types::AccountId) -> Result<(Monitor, Vec<Sample>)> {
        let account = account.get();
        let plan = sqlx::query("SELECT a.proxy_name proxy,a.revision,a.probe_seconds seconds,a.paused_until,
            v.revision candidate_revision,s.revision snapshot_revision,s.rebuilt_at,
            CASE WHEN isfinite(next_check) THEN next_check END next,enabled_models applied,proposed_models proposed,sampled_models_at sampled,
            ARRAY(SELECT group_id FROM account_groups WHERE account_id=a.id) groups
            FROM accounts a JOIN candidate_versions v ON v.account_id=a.id
            LEFT JOIN candidate_snapshots s ON s.account_id=a.id
            LEFT JOIN account_authorizations h ON h.account_id=coalesce(a.parent_id,a.id) WHERE a.id=$1")
            .bind(account)
            .try_map(read_monitor)
            .fetch_one(&self.ordinary).await?;
        let samples = sqlx::query("SELECT sampled_at AS at,origin,status,duration_ms,proxy_name proxy,directory_status directory,
            quota_source source,quota_unit,quota_value,remaining,resets_at,(remaining IS NOT NULL OR quota_value IS NOT NULL) AND sampled_at>now()-interval '10 minutes'
            AND (resets_at IS NULL OR resets_at>now()) fresh FROM probe_samples WHERE account_id=$1 ORDER BY id DESC LIMIT 32")
            .bind(account)
            .try_map(read_probe)
            .fetch_all(&self.ordinary).await?;
        Ok((plan, samples))
    }
}

impl PgGovernance {
    pub async fn set_policy(
        &self,
        change: application::resources::PolicyChange,
        allowed: &[i64],
    ) -> Result<()> {
        let application::resources::PolicyChange {
            write,
            accounts,
            proxy,
            seconds,
            paused_until,
        } = change;
        let accounts = accounts.into_iter().collect();
        let policy = Policy {
            accounts: &accounts,
            proxy: proxy.as_deref(),
            allowed,
            seconds,
            paused_until,
        };
        let cmd = Command::authenticated(write, command::ACCOUNT_POLICY, None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            if let Some(name) = policy
                .proxy
                .filter(|n| pool::resources::proxies::is_route(n))
            {
                sqlx::query("SELECT id FROM proxy_routes WHERE name=$1 FOR SHARE")
                    .bind(name)
                    .fetch_optional(&mut *w.tx)
                    .await?
                    .ok_or(Error::Stale)?;
            }
            let updated=sqlx::query("WITH selected AS MATERIALIZED (
                SELECT a.id FROM accounts a JOIN unnest($1::bigint[],$2::bigint[]) s(id,revision) USING(id,revision)
                WHERE a.parent_id IS NULL AND a.platform NOT IN ('simulated','compatible') AND ($3::text IS NULL OR
                   (EXISTS(SELECT FROM account_groups WHERE account_id=a.id) AND NOT EXISTS(
                      SELECT FROM account_groups WHERE account_id=a.id AND group_id<>ALL($4))))
                ORDER BY a.id FOR UPDATE OF a)
                UPDATE accounts SET probe_template=NULL,probe_revision=NULL,revision=revision+1,proxy_name=$3,probe_seconds=$5,paused_until=$6 WHERE id IN (SELECT id FROM selected)")
                .bind(&policy.accounts.ids).bind(&policy.accounts.revisions).bind(policy.proxy).bind(policy.allowed).bind(policy.seconds).bind(policy.paused_until)
                .execute(&mut *w.tx).await?;
            if updated.rows_affected() != policy.accounts.ids.len() as u64 {
                return Err(Error::Stale);
            }
            sqlx::query("UPDATE account_authorizations SET generation=nextval('entity_id'),health='unknown',next_check=now()
                WHERE account_id=ANY($1) AND leased_until IS NULL")
                .bind(&policy.accounts.ids).execute(&mut *w.tx).await?;
            if sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT FROM account_authorizations WHERE account_id=ANY($1) AND leased_until IS NOT NULL)")
                .bind(&policy.accounts.ids).fetch_one(&mut *w.tx).await? {return Err(Error::Conflict)}
            sqlx::query("INSERT INTO audit(actor,action,subject) SELECT $1,'account_policy',unnest($2::bigint[])")
                .bind(w.command.actor).bind(&policy.accounts.ids).execute(&mut *w.tx).await?;
        }
        w.commit().await?;
        Ok(())
    }

    pub async fn sync_models(
        &self,
        write: AuthenticatedWrite,
        account: i64,
        models: Vec<String>,
        sampled: Time,
    ) -> Result<()> {
        let cmd = Command::authenticated(write, "sync_models", Some(account));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let (proposed, sampled_at, fresh, healthy, idle): (
                Option<Vec<String>>,
                Option<Time>,
                bool,
                bool,
                bool,
            ) = sqlx::query_as(
                "SELECT proposed_models,sampled_models_at,
                            coalesce(sampled_models_at>now()-interval '10 minutes',false),
                            health='healthy',leased_until IS NULL
                     FROM account_authorizations WHERE account_id=$1 FOR UPDATE",
            )
            .bind(w.id)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Stale)?;
            let directory: Option<bool> = sqlx::query_scalar(
                "SELECT directory_status='ok' FROM probe_samples WHERE account_id=$1 ORDER BY id DESC LIMIT 1",
            ).bind(w.id).fetch_optional(&mut *w.tx).await?.flatten();
            if !pool::resources::can_sync_models(
                &models,
                proposed.as_deref(),
                sampled_at == Some(sampled),
                fresh,
                healthy && idle,
                directory == Some(true),
            ) {
                return Err(Error::Stale);
            }
            sqlx::query("UPDATE account_authorizations SET enabled_models=$2,generation=nextval('entity_id') WHERE account_id=$1")
                .bind(w.id).bind(models).execute(&mut *w.tx).await?;
        }
        w.commit().await?;
        Ok(())
    }
}
