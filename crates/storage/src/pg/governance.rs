use super::*;
use core_types::{AccountId, GroupId};
use pool::resources::ImportDecision;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
pub struct Replacement {
    pub account: i64,
    pub revision: i64,
    pub provider: String,
    pub platform: String,
    pub sealed: Vec<u8>,
    pub expires: Time,
}
impl PgGovernance {
    pub async fn replace_authorizations(
        &self,
        write: AuthenticatedWrite,
        mut rows: Vec<Replacement>,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "update_authorizations", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            rows.sort_by_key(|r| r.account);
            for row in rows {
                sqlx::query("UPDATE accounts SET revision=revision+1 WHERE id=$1 AND revision=$2 AND platform=$3 AND parent_id IS NULL RETURNING id")
              .bind(row.account).bind(row.revision).bind(row.platform).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
                sqlx::query("INSERT INTO account_authorizations(account_id,provider,sealed,expires_at) VALUES($1,$2,$3,$4)
                ON CONFLICT(account_id) DO UPDATE SET provider=$2,sealed=$3,expires_at=$4,generation=nextval('entity_id'),
                health='unknown',checked_at=NULL,leased_until=NULL,next_check=now(),proposed_models=NULL,sampled_models_at=NULL")
                .bind(row.account).bind(row.provider).bind(row.sealed).bind(row.expires).execute(&mut *w.tx).await?;
                sqlx::query("DELETE FROM probe_samples WHERE account_id=$1")
                    .bind(row.account)
                    .execute(&mut *w.tx)
                    .await?;
                sqlx::query("DELETE FROM model_pauses WHERE account_id=$1 OR account_id IN(SELECT id FROM accounts WHERE parent_id=$1)")
             .bind(row.account).execute(&mut *w.tx).await?;
                sqlx::query(
                    "INSERT INTO audit(actor,action,subject) VALUES($1,'account_authorize',$2)",
                )
                .bind(w.command.actor)
                .bind(row.account)
                .execute(&mut *w.tx)
                .await?;
            }
        }
        w.commit().await
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportAccount {
    pub source: String,
    pub external_id: String,
    pub name: String,
    pub platform: String,
    pub capacity: i32,
    pub cost_multiplier: String,
    pub groups: Vec<String>,
    pub proxy: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportProxy {
    pub name: String,
    pub transport: String,
    pub fallback: Option<String>,
    pub expires_at: Option<Time>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transfer {
    pub accounts: Vec<ImportAccount>,
    pub proxies: Vec<ImportProxy>,
}
#[derive(Serialize)]
pub struct Preview {
    pub preview_id: String,
    pub changes: BTreeMap<String, String>,
}

impl PgResourceInventory {
    pub async fn export_resources(&self) -> Result<Transfer> {
        // Explicit allowlists. Neither auth rows nor free-form headers are exported.
        let accounts = sqlx::query_scalar::<_, sqlx::types::Json<ImportAccount>>(
            "SELECT jsonb_build_object('source',source,'external_id',external_id,'name',name,
             'platform',platform,'capacity',capacity,'cost_multiplier',cost_multiplier::text,
             'groups',groups,'proxy',proxy) FROM resource_inventory ORDER BY id",
        )
        .fetch_all(&self.ordinary)
        .await?
        .into_iter()
        .map(|j| j.0)
        .collect();
        let proxies = self
            .proxy_routes()
            .await?
            .into_iter()
            .map(|p| ImportProxy {
                name: p.name,
                transport: p.transport,
                fallback: p.fallback,
                expires_at: p.expires_at.and_then(|at| Time::from_timestamp_micros(at.as_micros())),
            })
            .collect();
        Ok(Transfer { accounts, proxies })
    }
}

impl PgGovernance {
    pub async fn preview_resources(
        &self,
        actor: core_types::UserId,
        hash: &[u8],
        batch: &Transfer,
    ) -> Result<Preview> {
        let mut tx = self.ordinary.begin().await?;
        sqlx::query("DELETE FROM transfer_previews WHERE expires_at<=now()")
            .execute(&mut *tx)
            .await?;
        let mut changes = BTreeMap::new();
        for p in &batch.proxies {
            let status:String=sqlx::query_scalar("SELECT coalesce((SELECT CASE WHEN transport=$2 AND fallback IS NOT DISTINCT FROM $3 AND expires_at IS NOT DISTINCT FROM $4 THEN 'unchanged' ELSE 'conflict' END FROM proxy_routes WHERE name=$1),'create')")
                .bind(&p.name).bind(&p.transport).bind(&p.fallback).bind(p.expires_at).fetch_one(&mut *tx).await?;
            changes.insert(p.name.clone(), status);
        }
        for a in &batch.accounts {
            let status = account_diff(&mut tx, a).await?;
            changes.insert(
                format!("{}/{}", a.source, a.external_id),
                status.label().into(),
            );
        }
        let preview: i64 = sqlx::query_scalar(
            "INSERT INTO transfer_previews(actor,fingerprint) VALUES($1,$2) RETURNING id",
        )
        .bind(actor.get())
        .bind(hash)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Preview {
            preview_id: preview.to_string(),
            changes,
        })
    }

    pub async fn reconcile_sample(
        &self,
        write: AuthenticatedWrite,
        account: i64,
        call: core_types::CallId,
        invoice: &str,
        paid: &core_types::Amount,
    ) -> Result<()> {
        let cmd = Command::authenticated(write, "reconcile_cost", Some(account));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE cost_samples SET paid=$3,invoice_line=$4
                WHERE account_id=$1 AND call_id=$2 AND invoice_line IS NULL RETURNING call_id",
            )
            .bind(w.id)
            .bind(call.get())
            .bind(numeric(paid))
            .bind(invoice)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Conflict)?;
        }
        w.commit().await?;
        Ok(())
    }
}

async fn account_diff(tx: &mut Tx<'_>, a: &ImportAccount) -> Result<ImportDecision> {
    let (existing_matches, name_taken, bad_group) = sqlx::query_as(
        "WITH existing AS (
           SELECT name=$3 AND platform=$4 AND capacity=$5 AND cost_multiplier=$6::text::numeric
              AND proxy IS NOT DISTINCT FROM $7 AND groups @> $8::text[] AND groups <@ $8 AS matches
           FROM resource_inventory WHERE source=$1 AND external_id=$2
         ), facts AS (
           SELECT (SELECT matches FROM existing) matches,
             EXISTS(SELECT FROM accounts WHERE name=$3) taken
         )
         SELECT matches,taken,CASE WHEN matches IS NULL AND NOT taken THEN EXISTS(
           SELECT FROM unnest($8::text[]) wanted LEFT JOIN groups g ON g.id=wanted::bigint
           WHERE g.id IS NULL OR NOT(g.composite OR channel_accepts(g.id,$4))
         ) ELSE false END FROM facts",
    )
    .bind(&a.source)
    .bind(&a.external_id)
    .bind(&a.name)
    .bind(&a.platform)
    .bind(a.capacity)
    .bind(&a.cost_multiplier)
    .bind(&a.proxy)
    .bind(&a.groups)
    .fetch_one(&mut **tx)
    .await?;
    Ok(ImportDecision::decide(
        existing_matches,
        name_taken,
        bad_group,
    ))
}

async fn link(tx: &mut Tx<'_>, account: i64, groups: &[i64]) -> Result<()> {
    sqlx::query("UPDATE groups SET revision=revision+1 WHERE id=ANY($1)")
        .bind(groups)
        .execute(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO account_groups(account_id,group_id) SELECT $1,unnest($2::bigint[])")
        .bind(account)
        .bind(groups)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub headers: Value,
    pub enabled: bool,
    pub daily_samples: i32,
    pub upstream_rate: String,
}

#[derive(Clone)]
pub struct PgAccountReports {
    pub(super) ordinary: PgPool,
}

impl PgAccountReports {
    pub async fn account_policy(&self, account: AccountId) -> Result<Value> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('headers',a.header_overrides,'revision',a.revision::text,
          'enabled',coalesce(p.enabled,false),'daily_samples',p.daily_samples,'upstream_rate',p.upstream_rate::text)
          FROM accounts a LEFT JOIN cost_policies p ON p.account_id=a.id WHERE id=$1").bind(account.get()).fetch_one(&self.ordinary).await?)
    }

    pub async fn cost_report(&self, group: GroupId) -> Result<Vec<Value>> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('account_id',ag.account_id::text,'enabled',coalesce(p.enabled,false),
          'upstream_rate',p.upstream_rate::text,'samples',count(c.id),
          'sample_calls',coalesce(array_agg(c.id::text ORDER BY c.id) FILTER(WHERE c.id IS NOT NULL),'{}'),'revenue',sum(c.amount)::text,
          'estimated',sum(s.estimated)::text,'paid',sum(s.paid)::text,'paid_samples',count(s.paid),
          'projected_profit',sum(c.amount-coalesce(s.paid,s.estimated))::text)
          FROM account_groups ag LEFT JOIN cost_policies p USING(account_id)
          LEFT JOIN (cost_samples s JOIN calls c ON c.id=s.call_id AND c.group_id=$1)
           ON s.account_id=ag.account_id AND s.observed_at>now()-interval '24 hours'
          WHERE ag.group_id=$1 GROUP BY ag.account_id,p.enabled,p.upstream_rate ORDER BY ag.account_id")
          .bind(group.get()).fetch_all(&self.ordinary).await?)
    }
}

#[derive(Clone)]
pub struct PgGovernance {
    pub(super) ordinary: PgPool,
}

impl PgGovernance {
    pub async fn import_resources(
        &self,
        write: AuthenticatedWrite,
        preview: i64,
        batch: Transfer,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "import_resources", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("DELETE FROM transfer_previews WHERE actor=$1 AND id=$2 AND fingerprint=$3 AND expires_at>clock_timestamp() RETURNING id")
                .bind(w.command.actor).bind(preview).bind(&w.command.digest).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
            for p in batch.proxies {
                sqlx::query("INSERT INTO proxy_routes(id,name,transport,fallback,expires_at) VALUES(nextval('entity_id'),$1,$2,$3,$4)
                    ON CONFLICT(name) DO UPDATE SET name=excluded.name WHERE proxy_routes.transport=$2 AND proxy_routes.fallback IS NOT DISTINCT FROM $3 AND proxy_routes.expires_at IS NOT DISTINCT FROM $4 RETURNING id")
                    .bind(p.name).bind(p.transport).bind(p.fallback).bind(p.expires_at).fetch_optional(&mut *w.tx).await?.ok_or(Error::Conflict)?;
            }
            for a in batch.accounts {
                match account_diff(&mut w.tx, &a).await? {
                    ImportDecision::Unchanged => continue,
                    ImportDecision::CreateDisabled => {}
                    _ => return Err(Error::Conflict),
                }
                let groups = a
                    .groups
                    .iter()
                    .map(|s| s.parse::<i64>().map_err(|_| Error::Invalid))
                    .collect::<Result<Vec<_>>>()?;
                let id:i64=sqlx::query_scalar("INSERT INTO accounts(id,name,platform,cost_multiplier,enabled,proxy_name)
                    VALUES(nextval('entity_id'),$1,$2,$3::text::ledger_amount,false,$4) RETURNING id")
                    .bind(a.name).bind(a.platform).bind(a.cost_multiplier).bind(a.proxy).fetch_one(&mut *w.tx).await?;
                sqlx::query("INSERT INTO capacity VALUES('account',$1,$2,100000)")
                    .bind(id)
                    .bind(a.capacity)
                    .execute(&mut *w.tx)
                    .await?;
                sqlx::query("INSERT INTO provisioning_sources VALUES($1,$2,$3)")
                    .bind(a.source)
                    .bind(a.external_id)
                    .bind(id)
                    .execute(&mut *w.tx)
                    .await?;
                link(&mut w.tx, id, &groups).await?;
            }
        }
        w.commit().await
    }

    pub async fn shadow(
        &self,
        write: AuthenticatedWrite,
        parent: i64,
        name: String,
        dimension: String,
        groups: &[i64],
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "create_shadow", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let is_root: bool =
                sqlx::query_scalar("SELECT parent_id IS NULL FROM accounts WHERE id=$1 FOR SHARE")
                    .bind(parent)
                    .fetch_optional(&mut *w.tx)
                    .await?
                    .ok_or(Error::Denied)?;
            let allowed_groups: bool = sqlx::query_scalar(
                "SELECT NOT EXISTS(SELECT FROM unnest($2::bigint[]) wanted
                    WHERE NOT EXISTS(SELECT FROM account_groups WHERE account_id=$1 AND group_id=wanted))"
            ).bind(parent).bind(groups).fetch_one(&mut *w.tx).await?;
            if !pool::resources::can_shadow(is_root, allowed_groups) {
                return Err(Error::Denied);
            }
            sqlx::query("INSERT INTO accounts(id,name,platform,cost_multiplier,enabled,parent_id,quota_dimension,proxy_name,direct)
             SELECT $1,$2,platform,cost_multiplier,false,id,$4,proxy_name,direct FROM accounts WHERE id=$3")
                .bind(w.id).bind(name).bind(parent).bind(dimension).execute(&mut *w.tx).await?;
            link(&mut w.tx, w.id, groups).await?;
        }
        w.commit().await
    }

    pub async fn set_account_policy(
        &self,
        write: AuthenticatedWrite,
        account: i64,
        rev: i64,
        policy: Policy,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "account_policy", Some(account));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE accounts SET header_overrides=$3,revision=revision+1 WHERE id=$1 AND revision=$2 RETURNING id")
              .bind(w.id).bind(rev).bind(policy.headers).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
            sqlx::query("INSERT INTO cost_policies VALUES($1,$2,$3,$4::text::ledger_amount) ON CONFLICT(account_id) DO UPDATE SET
              enabled=$2,daily_samples=$3,upstream_rate=excluded.upstream_rate").bind(w.id).bind(policy.enabled).bind(policy.daily_samples).bind(policy.upstream_rate).execute(&mut *w.tx).await?;
        }
        w.commit().await
    }

    // Passive probes sample real settled usage, never submit a synthetic paid inference.
    pub async fn sample_costs(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        accounts: &[i64],
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "sample_costs", Some(group));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let ids:Vec<i64>=sqlx::query_scalar("SELECT p.account_id FROM cost_policies p JOIN account_groups ag USING(account_id)
                WHERE p.enabled AND ag.group_id=$1 AND p.account_id=ANY($2) ORDER BY p.account_id FOR UPDATE OF p")
                .bind(group).bind(accounts).fetch_all(&mut *w.tx).await?;
            if ids.is_empty() || ids.len() != accounts.len() {
                return Err(Error::Denied);
            }
            sqlx::query("INSERT INTO cost_samples(account_id,call_id,estimated)
             SELECT p.account_id,s.id,s.amount*p.upstream_rate FROM cost_policies p
             CROSS JOIN LATERAL (SELECT c.id,c.amount FROM attempts a JOIN calls c ON c.output_attempt=a.id
                WHERE a.account_id=p.account_id AND c.group_id=$1 AND c.state='settled'
                AND NOT EXISTS (SELECT FROM cost_samples x WHERE x.call_id=c.id AND x.account_id=p.account_id)
                ORDER BY a.started_at DESC LIMIT greatest(0,p.daily_samples-(SELECT count(*) FROM cost_samples x
                    WHERE x.account_id=p.account_id AND observed_at>now()-interval '24 hours'))) s
             WHERE p.account_id=ANY($2)").bind(group).bind(accounts).execute(&mut *w.tx).await?;
        }
        w.commit().await
    }
}
