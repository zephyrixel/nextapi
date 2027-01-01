use super::*;
use ::ledger::MeterSpec;
use core_types::{AccountId, Amount, CallId, GroupId, UserId};
use gateway::chat::{Invocation, Plan, Route};
use pool::selection::{OptionState, Selection, select};

#[derive(sqlx::FromRow)]
pub struct Group {
    pub adapters: Vec<(String, String)>,
    pub display_upstream: Vec<String>,
    pub composite: bool,
    pub platform: String,
    pub id: i64,
    pub name: String,
    pub revision: i64,
    pub models: Vec<String>,
}
#[derive(sqlx::FromRow)]
pub struct Account {
    pub direct: bool,
    pub parent_id: Option<i64>,
    pub quota_dimension: String,
    pub configured: bool,
    pub platform: String,
    pub id: i64,
    pub name: String,
    pub revision: i64,
    pub enabled: bool,
    pub ceiling: i32,
    pub groups: Vec<i64>,
    pub cost: String,
}
pub struct NewGroup {
    pub name: String,
    pub platform: String,
    pub models: Vec<String>,
    pub members: Vec<UserId>,
    pub mixed: bool,
    pub adapters: std::collections::BTreeMap<String, String>,
    pub display_upstream: Vec<String>,
}
pub struct Change {
    pub direct: bool,
    pub platform: Option<String>,
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub capacity: Option<i32>,
    pub groups: Option<Vec<GroupId>>,
    pub cost: Option<Amount>,
}
#[derive(Clone, sqlx::Type)]
#[sqlx(type_name = "price_step")]
pub struct PriceStepRow {
    pub units_from: i64,
    pub unit_price: String,
}

#[derive(sqlx::FromRow, Clone)]
pub struct RateRow {
    pub unit: String,
    pub output_unit: Option<String>,
    pub cached_unit: Option<String>,
    pub flex_multiplier: Option<String>,
    pub denominator: i64,
    pub factors: Vec<String>,
    pub steps: Vec<PriceStepRow>,
}

impl RateRow {
    pub(super) fn domain(&self) -> ::ledger::Rate {
        self.clone().into()
    }
}

impl From<RateRow> for ::ledger::Rate {
    fn from(row: RateRow) -> Self {
        Self {
            unit: row.unit,
            output_unit: row.output_unit,
            cached_unit: row.cached_unit,
            flex_multiplier: row.flex_multiplier,
            denominator: row.denominator,
            factors: row.factors,
            steps: row
                .steps
                .into_iter()
                .map(|step| ::ledger::PriceStep {
                    units_from: step.units_from,
                    unit_price: step.unit_price,
                })
                .collect(),
        }
    }
}

#[derive(sqlx::FromRow)]
pub struct Model {
    pub group_id: i64,
    pub is_fallback: bool,
    pub composite: bool,
    pub rules: sqlx::types::Json<Vec<pool::routes::Rule>>,
    pub platforms: Vec<String>,
    #[sqlx(rename = "group_revision")]
    pub revision: i64,
    pub model: String,
    pub billable: bool,
    pub basis_name: Option<String>,
    pub platform: String,
    pub providers: Vec<String>,
    pub costs: Vec<String>,
    #[sqlx(skip)]
    pub factor: Option<Amount>,
    pub margin: i32,
}

pub struct Catalog {
    pub display_upstream: bool,
    pub composite: bool,
    pub rules: Vec<pool::routes::Rule>,
    pub platforms: Vec<String>,
    pub group: GroupId,
    pub basis_name: Option<String>,
    pub basis: String,
    pub costs: std::collections::BTreeMap<AccountId, Amount>,
    margin: i32,
    authorizations: std::collections::BTreeMap<AccountId, (String, i64)>,
    pub route: Route,
    pub rate: ::ledger::Rate,
    selection: Selection,
}

impl Catalog {
    pub fn into_plan(
        self,
        invocation: Invocation,
        stream: bool,
        bound: u32,
        turn_digest: Option<Vec<u8>>,
    ) -> Result<Plan> {
        if invocation.group != self.group {
            return Err(Error::Denied);
        }
        Plan::new(
            invocation,
            self.route,
            stream,
            bound,
            turn_digest,
            self.selection,
            self.authorizations
                .into_iter()
                .map(|(a, (_, generation))| (a, generation))
                .collect(),
        )
        .ok_or(Error::Denied)
    }

    pub fn apply_margin(&mut self, factor: &Amount) -> Result<()> {
        self.selection
            .retain_profitable(&self.costs, factor, self.margin)
            .map_err(|_| Error::Denied)
    }

    pub fn provider(&self, id: AccountId) -> Option<&str> {
        self.authorizations.get(&id).map(|(p, _)| p.as_str())
    }
    pub fn candidates(&self) -> &[AccountId] {
        self.selection.candidates()
    }
    pub fn excluded(&self) -> &[AccountId] {
        self.selection.excluded()
    }
    pub fn require_account(&mut self, account: AccountId) {
        self.selection.prefer(account, true);
    }

    pub fn rank_routes<R>(
        &mut self,
        routes: Vec<R>,
        accepts: impl Fn(Option<&str>, &R) -> bool,
    ) -> pool::selection::RankedRoutes<R> {
        let providers = &self.authorizations;
        self.selection.rank_routes(routes, |account, route| {
            accepts(
                providers
                    .get(&account)
                    .map(|(provider, _)| provider.as_str()),
                route,
            )
        })
    }

    pub fn require_model_provider(&mut self, provider: &str, upstream: &str) -> Result<()> {
        if self
            .basis_name
            .as_deref()
            .is_some_and(|name| name != upstream)
        {
            return Err(Error::Denied);
        }
        self.require_provider(provider);
        Ok(())
    }

    pub fn require_provider(&mut self, provider: &str) {
        self.selection.retain(|account| {
            self.authorizations
                .get(&account)
                .is_some_and(|(name, _)| name == provider)
        });
    }
}

impl gateway::invoke::Catalog for Catalog {
    type Error = Error;

    fn model(&self) -> &str {
        &self.route.model
    }

    fn candidates(&self) -> &[AccountId] {
        self.selection.candidates()
    }

    fn pin(&mut self, id: AccountId, generation: i64) -> Result<()> {
        if !self
            .authorizations
            .get(&id)
            .is_some_and(|(_, version)| *version == generation)
            || !self.selection.candidates().contains(&id)
        {
            return Err(Error::Denied);
        }
        self.selection.prefer(id, true);
        Ok(())
    }

    fn into_plan(
        self,
        invocation: Invocation,
        stream: bool,
        bound: u32,
        turn: Option<Vec<u8>>,
    ) -> Result<Plan> {
        self.into_plan(invocation, stream, bound, turn)
    }
}

impl PgCatalog {
    pub async fn groups(&self, id: Option<GroupId>) -> Result<Vec<Group>> {
        Ok(sqlx::query_as("SELECT g.id,g.name,g.revision,g.composite,c.platform,
            ARRAY(SELECT ROW(model,adapter) FROM routes WHERE group_id=g.id AND adapter IS NOT NULL ORDER BY model) adapters,
            ARRAY(SELECT model FROM routes WHERE group_id=g.id AND display_upstream ORDER BY model) display_upstream,ARRAY(SELECT model FROM routes WHERE group_id=g.id ORDER BY model) models
            FROM groups g JOIN channels c ON c.group_id=g.id WHERE $1::bigint IS NULL OR g.id=$1 ORDER BY g.sort_order,created_at DESC,id DESC").bind(id.map(GroupId::get)).fetch_all(&self.ordinary).await?)
    }
}

#[derive(Clone)]
pub struct PgCatalogAdmin {
    pub(super) ordinary: PgPool,
}

impl PgCatalogAdmin {
    pub async fn create_group(
        &self,
        write: AuthenticatedWrite,
        group: NewGroup,
    ) -> Result<GroupId> {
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
                .await?;
            sqlx::query("INSERT INTO channels VALUES($1,$2)")
                .bind(w.id)
                .bind(platform)
                .execute(&mut *w.tx)
                .await?;
            let adapters: Vec<_> = models.iter().map(|m| adapters.get(m)).collect();
            sqlx::query("INSERT INTO routes(group_id,model,adapter,display_upstream)
                SELECT $1,model,adapter,model=ANY($4) FROM unnest($2::text[],$3::text[]) AS item(model,adapter)")
                .bind(w.id)
                .bind(&models).bind(adapters).bind(display_upstream)
                .execute(&mut *w.tx)
                .await?;
            sqlx::query("INSERT INTO memberships(group_id,user_id) SELECT $1,unnest($2::bigint[])")
                .bind(w.id)
                .bind(members.into_iter().map(UserId::get).collect::<Vec<_>>())
                .execute(&mut *w.tx)
                .await?;
        }
        Ok(w.commit().await?.try_into()?)
    }

    pub async fn save_account(
        &self,
        write: AuthenticatedWrite,
        existing: Option<(i64, i64)>,
        change: Change,
    ) -> Result<AccountId> {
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
                .await?;
                if current != rev {
                    return Err(Error::Stale);
                }
            }
            sqlx::query("SELECT id FROM groups WHERE id IN(SELECT group_id FROM account_groups WHERE account_id=$1) OR id=ANY($2)
                ORDER BY id FOR NO KEY UPDATE").bind(id).bind(&groups).fetch_all(&mut *tx).await?;
            sqlx::query("UPDATE groups SET revision=revision+1 WHERE id IN(SELECT group_id FROM account_groups WHERE account_id=$1) OR id=ANY($2)")
                .bind(id).bind(&groups).execute(&mut *tx).await?;
            if existing.is_some() {
                sqlx::query("UPDATE accounts SET name=coalesce($2,name),enabled=coalesce($3,enabled),cost_multiplier=coalesce($4,cost_multiplier),revision=revision+1 WHERE id=$1")
                    .bind(id).bind(change.name).bind(change.enabled).bind(cost).execute(&mut *tx).await?;
                if let Some(limit) = change.capacity {
                    sqlx::query(
                        "UPDATE capacity SET ceiling=$2 WHERE kind='account' AND resource_id=$1",
                    )
                    .bind(id)
                    .bind(limit)
                    .execute(&mut *tx)
                    .await?;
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
                .await?;
                sqlx::query("INSERT INTO capacity VALUES('account',$1,$2,100000)")
                    .bind(id)
                    .bind(change.capacity)
                    .execute(&mut *tx)
                    .await?;
            }
            if let Some(groups) = groups {
                sqlx::query("DELETE FROM account_groups WHERE account_id=$1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("INSERT INTO account_groups(account_id,group_id) SELECT $1,unnest($2::bigint[])")
                    .bind(id)
                    .bind(groups)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        Ok(w.commit().await?.try_into()?)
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

impl PgCatalog {
    pub async fn accounts(&self, id: Option<AccountId>) -> Result<Vec<Account>> {
        Ok(sqlx::query_as("SELECT a.id,a.name,a.platform,a.revision,a.enabled,a.direct,a.parent_id,a.quota_dimension,
            (a.platform IN ('simulated','compatible') OR EXISTS(SELECT FROM account_authorizations auth WHERE auth.account_id=coalesce(a.parent_id,a.id))) configured,c.ceiling,a.cost_multiplier::text cost,
            ARRAY(SELECT group_id FROM account_groups WHERE account_id=a.id ORDER BY group_id) groups
            FROM accounts a JOIN capacity c ON c.kind='account' AND c.resource_id=coalesce(a.parent_id,a.id)
            WHERE $1::bigint IS NULL OR a.id=$1 ORDER BY created_at DESC,id DESC").bind(id.map(AccountId::get)).fetch_all(&self.ordinary).await?)
    }
    pub async fn models(&self, user: i64, groups: &[i64], meter: MeterSpec) -> Result<Vec<Model>> {
        #[derive(sqlx::FromRow)]
        struct Row {
            #[sqlx(flatten)]
            model: Model,
            membership_factor: String,
            #[sqlx(flatten)]
            tariff: tariffs::Snapshot,
        }
        let rows: Vec<Row> = sqlx::query_as(concat!(
            "WITH group_tariffs AS MATERIALIZED (
                SELECT tariff_input.group_id, tariff.* FROM
                    (SELECT id AS group_id,now() AS at FROM groups WHERE id=ANY($1)) tariff_input
                CROSS JOIN LATERAL (", include_str!("tariff_snapshot.sql"), ") tariff
            )
            SELECT g.id group_id,g.revision AS group_revision,r.model,coalesce(r.adapter,ch.platform) platform,g.composite,g.route_rules rules,
            ($2='total_tokens' AND EXISTS(SELECT FROM routing_defaults d WHERE d.group_id=g.id AND d.fallback_model=r.model)
              AND NOT EXISTS(SELECT FROM routes named WHERE named.group_id=g.id AND named.model='default')) is_fallback,
            ARRAY(SELECT DISTINCT a.platform FROM account_groups ag JOIN accounts a ON a.id=ag.account_id WHERE ag.group_id=g.id) platforms,p.id IS NOT NULL billable,p.basis_name,
            ARRAY(SELECT coalesce(a.provider,'') FROM inference_routes a
                  JOIN accounts owner ON owner.id=a.id
                  WHERE a.group_id=g.id AND a.model=r.model ORDER BY a.id) providers,
            ARRAY(SELECT owner.cost_multiplier::text FROM inference_routes a
                  JOIN accounts owner ON owner.id=a.id
                  WHERE a.group_id=g.id AND a.model=r.model ORDER BY a.id) costs,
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
            .map(|mut row| {
                let factor = match factors.entry(row.model.group_id) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => entry.insert(
                        row.tariff
                            .factors()?
                            .discovery(&row.membership_factor)
                            .map_err(|_| Error::Invalid)?,
                    ),
                };
                row.model.factor.clone_from(factor);
                Ok(row.model)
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

    pub async fn personalize(
        &self,
        catalog: &mut Catalog,
        invocation: &Invocation,
        previous: Option<CallId>,
        affinity: Option<&[u8]>,
    ) -> Result<()> {
        personalize(&self.ordinary, catalog, invocation, previous, affinity).await
    }
}

pub(super) async fn catalog_for<'a>(
    db: impl sqlx::PgExecutor<'a>,
    group: GroupId,
    model: &str,
    at: Option<Time>,
    meter: MeterSpec,
) -> Result<Catalog> {
    #[derive(sqlx::FromRow)]
    struct Row {
        composite: bool,
        rules: sqlx::types::Json<Vec<pool::routes::Rule>>,
        claim: String,
        public_model: String,
        platform: String,
        display_upstream: bool,
        revision: i64,
        route: i64,
        price: i64,
        basis_name: Option<String>,
        basis: String,
        margin: i32,
        cost: String,
        #[sqlx(flatten)]
        rate: RateRow,
        id: i64,
        enabled: bool,
        provider: Option<String>,
        generation: Option<i64>,
        ceiling: i32,
        used: i64,
    }
    let rows = sqlx::query_as::<_, Row>(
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
    let mut options = rows
        .iter()
        .map(|r| {
            let account = AccountId::try_from(r.id)?;
            let cost = ::ledger::charge::usd(&r.cost).map_err(|_| Error::Invalid)?;
            let atoms = cost.atoms();
            costs.insert(account, cost);
            if let (Some(name), Some(generation)) = (&r.provider, r.generation) {
                authorizations.insert(account, (name.clone(), generation));
            }
            Ok(OptionState {
                account,
                enabled: r.enabled,
                ceiling: r.ceiling as u32,
                in_use: r.used as u32,
                cost: atoms,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Catalog {
        display_upstream: info.display_upstream,
        composite: info.composite,
        rules: info.rules.0.clone(),
        platforms: rows
            .iter()
            .map(|r| r.claim.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect(),
        costs,
        margin: info.margin,
        basis_name: info.basis_name.clone(),
        basis: info.basis.clone(),
        authorizations,
        group,
        route: Route {
            platform: info.platform.parse().map_err(|_| Error::Denied)?,
            model: info.public_model.clone(),
            revision: info.revision,
            route_id: info.route.try_into()?,
            price_id: info.price.try_into()?,
            meter,
        },
        rate: info.rate.clone().into(),
        selection: select(&mut options, None),
    })
}

pub(super) async fn personalize<'a>(
    db: impl sqlx::PgExecutor<'a>,
    catalog: &mut Catalog,
    invocation: &Invocation,
    previous: Option<CallId>,
    affinity: Option<&[u8]>,
) -> Result<()> {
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
    .bind(&catalog.route.model)
    .bind(invocation.revision)
    .bind(previous.map(CallId::get))
    .bind(affinity)
    .fetch_one(db)
    .await?;
    catalog.apply_margin(&tariff.rounded(&membership_factor)?)?;
    if let Some(id) = account {
        catalog.selection.prefer(id.try_into()?, previous.is_some())
    } else if previous.is_some() {
        return Err(Error::Denied);
    }
    Ok(())
}

pub(super) fn supports_margin(cost: &str, factor: Option<&str>, margin: i32) -> Result<bool> {
    let Some(factor) = factor else {
        return Ok(false);
    };
    let cost = ::ledger::charge::usd(cost).map_err(|_| Error::Invalid)?;
    let factor = ::ledger::charge::usd(factor).map_err(|_| Error::Invalid)?;
    Ok(pool::selection::profitable(&cost, &factor, margin))
}
