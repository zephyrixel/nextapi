use super::*;
use ::ledger::MeterSpec;
use application::{
    catalog::{Account, Change, Edit, Filter, Group, NewGroup, Read},
    write::Failure,
};
use core_types::{AccountId, CallId, GroupId, UserId};
use gateway::{
    chat::{Invocation, Route},
    invoke::{Catalog, SelectionContext},
};
use pool::selection::{OptionState, select};
use sqlx::Row as _;

#[derive(sqlx::Type)]
#[sqlx(type_name = "price_step")]
struct PriceStepRow {
    units_from: i64,
    unit_price: String,
}

/// Only the PostgreSQL composite needs its own representation. Decode
/// directly into the same rate used by discovery, admission and settlement.
pub(super) struct RateRow(pub(super) ::ledger::Rate);

impl sqlx::FromRow<'_, sqlx::postgres::PgRow> for RateRow {
    fn from_row(row: &sqlx::postgres::PgRow) -> sqlx::Result<Self> {
        let steps: Vec<PriceStepRow> = row.try_get("steps")?;
        Ok(Self(::ledger::Rate {
            unit: row.try_get("unit")?,
            output_unit: row.try_get("output_unit")?,
            cached_unit: row.try_get("cached_unit")?,
            flex_multiplier: row.try_get("flex_multiplier")?,
            denominator: row.try_get("denominator")?,
            factors: row.try_get("factors")?,
            steps: steps
                .into_iter()
                .map(|step| ::ledger::PriceStep {
                    units_from: step.units_from,
                    unit_price: step.unit_price,
                })
                .collect(),
        }))
    }
}

#[derive(Clone)]
pub struct PgCatalogAdmin {
    pub(super) ordinary: PgPool,
}

impl Edit for PgCatalogAdmin {
    async fn create_group(
        &self,
        write: AuthenticatedWrite,
        group: NewGroup,
    ) -> std::result::Result<GroupId, Failure> {
        let cmd = Command::authenticated(write, "create_group", None);
        let NewGroup {
            name,
            platform,
            models,
            members,
            mixed,
            adapters,
            display_upstream,
        } = group;
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("INSERT INTO groups(id,name,composite) VALUES($1,$2,$3)")
                .bind(w.id)
                .bind(name)
                .bind(mixed && adapters.is_empty())
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            sqlx::query("INSERT INTO channels VALUES($1,$2)")
                .bind(w.id)
                .bind(platform)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            let adapters: Vec<_> = models.iter().map(|m| adapters.get(m)).collect();
            sqlx::query("INSERT INTO routes(group_id,model,adapter,display_upstream)
                SELECT $1,model,adapter,model=ANY($4) FROM unnest($2::text[],$3::text[]) AS item(model,adapter)")
                .bind(w.id)
                .bind(&models).bind(adapters).bind(display_upstream)
                .execute(&mut *w.tx)
                .await.map_err(Error::from)?;
            sqlx::query("INSERT INTO memberships(group_id,user_id) SELECT $1,unnest($2::bigint[])")
                .bind(w.id)
                .bind(members.into_iter().map(UserId::get).collect::<Vec<_>>())
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
        }
        w.commit().await?.try_into().map_err(|_| Failure::Invalid)
    }

    async fn save_account(
        &self,
        write: AuthenticatedWrite,
        existing: Option<(i64, i64)>,
        change: Change,
    ) -> std::result::Result<AccountId, Failure> {
        let cmd = match existing {
            Some((account, _)) => Command::authenticated(write, "update_account", Some(account)),
            None => Command::authenticated(write, "create_account", None),
        };
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let id = w.id;
            let tx = &mut *w.tx;
            let cost = change.cost.as_ref().map(numeric);
            let groups = change
                .groups
                .map(|ids| ids.into_iter().map(GroupId::get).collect::<Vec<_>>());
            if let Some((_, rev)) = existing {
                // Serialize edits before enumerating both old and new groups.
                let current: i64 = sqlx::query_scalar(
                    "SELECT revision FROM accounts WHERE id=$1 AND ($2 OR parent_id IS NULL) FOR NO KEY UPDATE",
                )
                .bind(id).bind(change.capacity.is_none())
                .fetch_one(&mut *tx)
                .await.map_err(Error::from)?;
                if current != rev {
                    return Err(Failure::Stale);
                }
            }
            sqlx::query("SELECT id FROM groups WHERE id IN(SELECT group_id FROM account_groups WHERE account_id=$1) OR id=ANY($2)
                ORDER BY id FOR NO KEY UPDATE").bind(id).bind(&groups).fetch_all(&mut *tx).await.map_err(Error::from)?;
            sqlx::query("UPDATE groups SET revision=revision+1 WHERE id IN(SELECT group_id FROM account_groups WHERE account_id=$1) OR id=ANY($2)")
                .bind(id).bind(&groups).execute(&mut *tx).await.map_err(Error::from)?;
            if existing.is_some() {
                sqlx::query("UPDATE accounts SET name=coalesce($2,name),enabled=coalesce($3,enabled),cost_multiplier=coalesce($4,cost_multiplier),revision=revision+1 WHERE id=$1")
                    .bind(id).bind(change.name).bind(change.enabled).bind(cost).execute(&mut *tx).await.map_err(Error::from)?;
                if let Some(limit) = change.capacity {
                    sqlx::query(
                        "UPDATE capacity SET ceiling=$2 WHERE kind='account' AND resource_id=$1",
                    )
                    .bind(id)
                    .bind(limit)
                    .execute(&mut *tx)
                    .await
                    .map_err(Error::from)?;
                }
            } else {
                sqlx::query(
                    "INSERT INTO accounts(id,name,enabled,cost_multiplier,platform,direct) VALUES($1,$2,$3,$4,$5,$6)",
                )
                .bind(id)
                .bind(change.name)
                .bind(change.enabled)
                .bind(cost).bind(change.platform).bind(change.direct)
                .execute(&mut *tx)
                .await.map_err(Error::from)?;
                sqlx::query("INSERT INTO capacity VALUES('account',$1,$2,100000)")
                    .bind(id)
                    .bind(change.capacity)
                    .execute(&mut *tx)
                    .await
                    .map_err(Error::from)?;
            }
            if let Some(groups) = groups {
                sqlx::query("DELETE FROM account_groups WHERE account_id=$1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(Error::from)?;
                sqlx::query("INSERT INTO account_groups(account_id,group_id) SELECT $1,unnest($2::bigint[])")
                    .bind(id)
                    .bind(groups)
                    .execute(&mut *tx)
                    .await.map_err(Error::from)?;
            }
        }
        w.commit().await?.try_into().map_err(|_| Failure::Invalid)
    }
}

#[derive(Clone)]
pub struct PgPricing {
    pub(super) ordinary: PgPool,
}

impl PgPricing {
    pub async fn add_price(
        &self,
        write: AuthenticatedWrite,
        price: gateway::pricing::Price,
        basis_name: Option<String>,
    ) -> Result<core_types::PriceId> {
        let cmd = Command::authenticated(write, "create_price", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let steps: Vec<PriceStepRow> = price
                .rate
                .steps
                .iter()
                .cloned()
                .map(|step| PriceStepRow {
                    units_from: step.units_from,
                    unit_price: step.unit_price,
                })
                .collect();
            sqlx::query("UPDATE groups SET revision=revision+1 WHERE id=$1")
                .bind(price.group.get())
                .execute(&mut *w.tx)
                .await?;
            sqlx::query("INSERT INTO prices(group_id,id,model,unit_price,starts_at,ends_at,denominator,factors,source,dimension,steps,output_unit_price,flex_multiplier,cached_input_unit_price,basis,basis_name) VALUES($2,$1,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12::text::ledger_amount,$13::text::ledger_amount,$14::text::ledger_amount,$15,$16)")
                .bind(w.id)
                .bind(price.group.get())
                .bind(price.model)
                .bind(numeric(&::ledger::charge::usd(&price.rate.unit).map_err(|_|Error::Invalid)?))
                .bind(price.from)
                .bind(price.to)
                .bind(price.rate.denominator).bind(price.rate.factors).bind(price.source).bind(price.meter.name()).bind(steps).bind(price.rate.output_unit).bind(price.rate.flex_multiplier).bind(price.rate.cached_unit).bind(price.basis.name()).bind(basis_name)
                .execute(&mut *w.tx)
                .await?;
        }
        Ok(w.commit().await?.try_into()?)
    }
}

projection!(GroupRow => Group {
    id: i64, name: String, revision: i64, created_at: Time,
    sort_order: i32, composite: bool, platform: String, adapters: Vec<(String, String)>,
    display_upstream: Vec<String>, models: Vec<String>,
});

projection!(AccountRow => Account {
    id: i64, name: String, revision: i64, created_at: Time,
    platform: String, enabled: bool, direct: bool, parent_id: Option<i64>, quota_dimension: String,
    configured: bool, ceiling: i32, cost: String, groups: Vec<i64>,
});

impl Read for PgCatalog {
    async fn groups(&self, f: Filter) -> std::result::Result<Vec<Group>, Failure> {
        let rows = sqlx::query_as::<_, GroupRow>(
            "SELECT g.id,g.name,g.revision,g.created_at,g.sort_order,g.composite,c.platform,
            ARRAY(SELECT ROW(model,adapter) FROM routes WHERE group_id=g.id AND adapter IS NOT NULL ORDER BY model) adapters,
            ARRAY(SELECT model FROM routes WHERE group_id=g.id AND display_upstream ORDER BY model) display_upstream,
            ARRAY(SELECT model FROM routes WHERE group_id=g.id ORDER BY model) models
            FROM groups g JOIN channels c ON c.group_id=g.id
            WHERE ($1::bigint IS NULL OR g.id=$1)
              AND ($2::timestamptz IS NULL OR g.created_at>=$2) AND ($3::timestamptz IS NULL OR g.created_at<$3)
              AND ($4::text IS NULL OR EXISTS (SELECT FROM routes WHERE group_id=g.id AND model=$4))
              AND ($5::int IS NULL OR g.sort_order>$5 OR (g.sort_order=$5 AND (g.created_at,g.id)<($6,$7)))
            ORDER BY g.sort_order,g.created_at DESC,g.id DESC LIMIT $8")
            .bind(f.id.or(f.group)).bind(f.from).bind(f.until).bind(f.model).bind(f.after_order)
            .bind(f.before.map(|p| p.0)).bind(f.before.map(|p| p.1)).bind(f.limit)
            .fetch_all(&self.ordinary).await.map_err(Error::from)?;
        Ok(project_rows(rows))
    }

    async fn accounts(&self, f: Filter) -> std::result::Result<Vec<Account>, Failure> {
        let rows = sqlx::query_as::<_, AccountRow>(
            "SELECT a.id,a.name,a.platform,a.revision,a.created_at,a.enabled,a.direct,a.parent_id,a.quota_dimension,
            (a.platform IN ('simulated','compatible') OR EXISTS(SELECT FROM account_authorizations auth WHERE auth.account_id=coalesce(a.parent_id,a.id))) configured,c.ceiling,a.cost_multiplier::text cost,
            ARRAY(SELECT group_id FROM account_groups WHERE account_id=a.id ORDER BY group_id) groups
            FROM accounts a JOIN capacity c ON c.kind='account' AND c.resource_id=coalesce(a.parent_id,a.id)
            WHERE ($1::bigint IS NULL OR a.id=$1)
              AND ($2::timestamptz IS NULL OR a.created_at>=$2) AND ($3::timestamptz IS NULL OR a.created_at<$3)
              AND ($4::boolean IS NULL OR a.enabled=$4)
              AND (($5::bigint IS NULL AND $6::text IS NULL) OR EXISTS (
                  SELECT FROM account_groups ag WHERE ag.account_id=a.id AND ($5 IS NULL OR ag.group_id=$5)
                  AND ($6 IS NULL OR EXISTS (SELECT FROM routes WHERE group_id=ag.group_id AND model=$6))))
              AND ($7::timestamptz IS NULL OR (a.created_at,a.id)<($7,$8))
            ORDER BY a.created_at DESC,a.id DESC LIMIT $9")
            .bind(f.id).bind(f.from).bind(f.until).bind(f.enabled).bind(f.group).bind(f.model)
            .bind(f.before.map(|p| p.0)).bind(f.before.map(|p| p.1)).bind(f.limit)
            .fetch_all(&self.ordinary).await.map_err(Error::from)?;
        Ok(project_rows(rows))
    }
}

impl PgCatalog {
    pub async fn models(
        &self,
        user: i64,
        groups: &[i64],
        meter: MeterSpec,
    ) -> Result<Vec<gateway::discovery::Model>> {
        let rows = sqlx::query(concat!(
            "WITH group_tariffs AS MATERIALIZED (
                SELECT tariff_input.group_id, tariff.* FROM
                    (SELECT id AS group_id,now() AS at FROM groups WHERE id=ANY($1)) tariff_input
                CROSS JOIN LATERAL (", include_str!("tariff_snapshot.sql"), ") tariff
            )
            SELECT g.id group_id,g.revision AS group_revision,r.model,coalesce(r.adapter,ch.platform) platform,g.composite,g.route_rules rules,
            (r.model<>'default' AND r.model IS NOT DISTINCT FROM declared_model(g.id,'default',$2)) is_fallback,
            ARRAY(SELECT DISTINCT a.platform FROM account_groups ag JOIN accounts a ON a.id=ag.account_id WHERE ag.group_id=g.id) platforms,p.id IS NOT NULL billable,p.basis_name,
            ARRAY(SELECT ROW(a.provider,owner.cost_multiplier::text) FROM inference_routes a
                  JOIN accounts owner ON owner.id=a.id
                  WHERE a.group_id=g.id AND a.model=r.model ORDER BY a.id) sources,
            coalesce(m.price_factor,1)::text membership_factor,t.usage_only,t.enforce_grant_window,t.periods,t.revision,
            g.min_margin_bps+g.buffer_bps margin
            FROM routes r JOIN channels ch ON ch.group_id=r.group_id JOIN groups g ON g.id=r.group_id
            JOIN group_tariffs t ON t.group_id=g.id
            JOIN memberships m ON m.group_id=g.id AND m.user_id=$3
            LEFT JOIN LATERAL (SELECT id,basis_name FROM prices
                WHERE group_id=g.id AND model=r.model AND dimension=$2 AND now()>=starts_at AND now()<ends_at
                ORDER BY priority,id DESC LIMIT 1) p ON true
            WHERE g.id=ANY($1) ORDER BY g.id,r.model"))
            .bind(groups).bind(meter.name()).bind(user).fetch_all(&self.ordinary).await?;
        let mut factors = std::collections::BTreeMap::new();
        rows.into_iter()
            .map(|row| {
                let group_id = row.try_get("group_id")?;
                let factor = match factors.entry(group_id) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let tariff: tariffs::Snapshot = sqlx::FromRow::from_row(&row)?;
                        entry.insert(
                            tariff
                                .factors()?
                                .discovery(row.try_get("membership_factor")?)
                                .map_err(|_| Error::Invalid)?,
                        )
                    }
                };
                let sources: Vec<(Option<String>, String)> = row.try_get("sources")?;
                let rules: sqlx::types::Json<Vec<pool::routes::Rule>> = row.try_get("rules")?;
                Ok(gateway::discovery::Model {
                    group_id,
                    is_fallback: row.try_get("is_fallback")?,
                    composite: row.try_get("composite")?,
                    rules: rules.0,
                    platforms: row.try_get("platforms")?,
                    revision: row.try_get("group_revision")?,
                    model: row.try_get("model")?,
                    billable: row.try_get("billable")?,
                    basis_name: row.try_get("basis_name")?,
                    platform: row.try_get("platform")?,
                    sources: sources
                        .into_iter()
                        .map(|(provider, cost)| (provider, ::ledger::charge::usd(&cost).ok()))
                        .collect(),
                    factor: factor.clone(),
                    margin: row.try_get("margin")?,
                })
            })
            .collect()
    }
}

#[derive(Clone)]
pub struct PgCatalog {
    pub(super) ordinary: PgPool,
}

impl PgCatalog {
    pub async fn catalog_for(
        &self,
        group: GroupId,
        model: &str,
        at: Option<Time>,
        meter: MeterSpec,
    ) -> Result<Catalog> {
        catalog_for(&self.ordinary, group, model, at, meter).await
    }

    pub async fn selection_context(
        &self,
        model: &str,
        invocation: &Invocation,
        previous: Option<CallId>,
        affinity: Option<&[u8]>,
    ) -> Result<SelectionContext> {
        selection_context(&self.ordinary, model, invocation, previous, affinity).await
    }
}

pub(super) async fn catalog_for<'a>(
    db: impl sqlx::PgExecutor<'a>,
    group: GroupId,
    model: &str,
    at: Option<Time>,
    meter: MeterSpec,
) -> Result<Catalog> {
    use sqlx::FromRow as _;
    let rows = sqlx::query(
        "SELECT coalesce(r.adapter,ch.platform) platform,r.display_upstream,g.composite,
            g.route_rules rules,a.platform claim,r.model public_model,g.revision,r.id route,
            p.id price,p.basis,p.basis_name,(g.min_margin_bps+g.buffer_bps) margin,
            a.cost_multiplier::text cost,p.unit_price::text unit,p.output_unit_price::text output_unit,
            p.cached_input_unit_price::text cached_unit,p.flex_multiplier::text flex_multiplier,
            p.denominator,p.factors,p.steps,a.id,ia.id IS NOT NULL enabled,ia.provider,ia.generation,c.ceiling,
            (SELECT count(*) FROM slot s WHERE s.kind='account' AND s.resource_id=coalesce(a.parent_id,a.id)
              AND (s.expires_at>now() OR s.hold_until_confirmed)) used
         FROM groups g JOIN channels ch ON ch.group_id=g.id JOIN routes r ON r.group_id=g.id
         JOIN LATERAL (
            SELECT id,basis,basis_name,unit_price,output_unit_price,cached_input_unit_price,
                   flex_multiplier,denominator,factors,steps
            FROM prices WHERE group_id=g.id AND model=r.model AND dimension=$4
              AND starts_at<=coalesce($3,now()) AND ends_at>coalesce($3,now())
            ORDER BY priority,id DESC LIMIT 1
         ) p ON true
         JOIN account_groups ag ON ag.group_id=g.id JOIN accounts a ON a.id=ag.account_id
         JOIN capacity c ON c.kind='account' AND c.resource_id=coalesce(a.parent_id,a.id)
         LEFT JOIN inference_routes ia ON ia.id=a.id AND ia.group_id=g.id AND ia.model=r.model
         WHERE g.id=$1 AND r.model=declared_model($1,$2,$4)",
    )
    .bind(group.get())
    .bind(model)
    .bind(at)
    .bind(meter.name())
    .fetch_all(db)
    .await?;
    let info = rows.first().ok_or(Error::Denied)?;
    let mut costs = std::collections::BTreeMap::new();
    let mut authorizations = std::collections::BTreeMap::new();
    let mut platforms = std::collections::BTreeSet::new();
    let mut options = Vec::with_capacity(rows.len());
    for row in &rows {
        let account = AccountId::try_from(row.try_get::<i64, _>("id")?)?;
        let cost = ::ledger::charge::usd(row.try_get("cost")?).map_err(|_| Error::Invalid)?;
        options.push(OptionState {
            account,
            enabled: row.try_get("enabled")?,
            ceiling: row.try_get::<i32, _>("ceiling")? as u32,
            in_use: row.try_get::<i64, _>("used")? as u32,
            cost: cost.atoms(),
        });
        costs.insert(account, cost);
        platforms.insert(row.try_get::<String, _>("claim")?);
        if let (Some(name), Some(generation)) =
            (row.try_get("provider")?, row.try_get("generation")?)
        {
            authorizations.insert(account, (name, generation));
        }
    }
    Ok(Catalog {
        display_upstream: info.try_get("display_upstream")?,
        composite: info.try_get("composite")?,
        rules: info.try_get::<sqlx::types::Json<_>, _>("rules")?.0,
        platforms: platforms.into_iter().collect(),
        costs,
        margin: info.try_get("margin")?,
        basis_name: info.try_get("basis_name")?,
        basis: info.try_get("basis")?,
        authorizations,
        group,
        route: Route {
            platform: info
                .try_get::<&str, _>("platform")?
                .parse()
                .map_err(|_| Error::Denied)?,
            model: info.try_get("public_model")?,
            revision: info.try_get("revision")?,
            route_id: info.try_get::<i64, _>("route")?.try_into()?,
            price_id: info.try_get::<i64, _>("price")?.try_into()?,
            meter,
        },
        rate: RateRow::from_row(info)?.0,
        selection: select(&mut options, None),
    })
}

pub(super) async fn selection_context<'a>(
    db: impl sqlx::PgExecutor<'a>,
    model: &str,
    invocation: &Invocation,
    previous: Option<CallId>,
    affinity: Option<&[u8]>,
) -> Result<SelectionContext> {
    #[derive(sqlx::FromRow)]
    struct Context {
        membership_factor: String,
        account: Option<i64>,
        #[sqlx(flatten)]
        tariff: tariffs::Snapshot,
    }
    let Context { membership_factor, account, tariff } = sqlx::query_as(concat!(
        "SELECT coalesce(m.price_factor,1)::text membership_factor,t.*,
            (SELECT a.account_id FROM calls c JOIN quotes q ON q.id=c.id JOIN attempts a ON a.id=c.output_attempt
             WHERE c.user_id=$1 AND c.grant_id=$3 AND c.group_id=$2 AND c.model=$4 AND q.grant_revision=$5
               AND c.state='settled' AND (c.id=$6 OR ($6 IS NULL AND q.affinity=$7 AND q.created_at>now()-interval '1 hour'))
             ORDER BY q.created_at DESC LIMIT 1) account
         FROM memberships m
         CROSS JOIN (SELECT $2::bigint AS group_id,now() AS at) tariff_input
         CROSS JOIN LATERAL (", include_str!("tariff_snapshot.sql"), ") t
         WHERE m.user_id=$1 AND m.group_id=$2"
    ))
    .bind(invocation.user.get())
    .bind(invocation.group.get())
    .bind(invocation.grant.get())
    .bind(model)
    .bind(invocation.revision)
    .bind(previous.map(CallId::get))
    .bind(affinity)
    .fetch_one(db)
    .await?;
    Ok(SelectionContext {
        factor: tariff.rounded(&membership_factor)?,
        account: account.map(AccountId::try_from).transpose()?,
    })
}

pub(super) fn supports_margin(cost: &str, factor: Option<&str>, margin: i32) -> Result<bool> {
    let Some(factor) = factor else {
        return Ok(false);
    };
    let cost = ::ledger::charge::usd(cost).map_err(|_| Error::Invalid)?;
    let factor = ::ledger::charge::usd(factor).map_err(|_| Error::Invalid)?;
    Ok(pool::selection::profitable(&cost, &factor, margin))
}
