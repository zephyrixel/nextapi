use super::wake_account;
use api::http::{bind, control, federation};
use axum::Router;
use runtime::routing;
use runtime::{
    checks::{
        self, Checks,
        connectors::SearchConnector,
        monitor::{Monitor, ProxyPolicy, Scheduling},
        transfer::{self, Imports},
    },
    identity::factors::Verification,
    routing::Discovery,
};
use std::sync::Arc;
use storage::{PgPools, RedisWaitRoom};

pub(super) fn bind_resources(
    db: &PgPools,
    checks: Checks,
    authorization: checks::Authorization,
    verification: Verification,
    discovery: Discovery,
    waiting: Arc<RedisWaitRoom>,
) -> Router {
    let connections = checks.clients.as_ref().map(|t| t.connections.clone());
    let proxies = ProxyPolicy {
        routes: db.proxy_routes(),
        config: connections.clone(),
    };
    let monitor = Monitor {
        reports: db.account_reports(),
        inventory: db.resource_inventory(),
        connections: connections.clone(),
    };
    let scheduling = Scheduling {
        proxies: proxies.clone(),
        governance: db.governance(),
        inventory: db.resource_inventory(),
        results: db.operation_results(),
    };
    let imports = Imports {
        proxies,
        governance: db.governance(),
    };
    let search = SearchConnector {
        connections: connections.clone(),
        search: db.search(),
        waiting: waiting.clone(),
    };
    let binding = checks::DirectBinding {
        clients: checks.clients.clone(),
        authorization,
        catalog: db.catalog(),
    };
    let resets = checks::resets::Offers {
        account_egress: db.account_egress(),
        transport: checks.clients.clone(),
        proxy_routes: db.proxy_routes(),
        resets: db.resets(),
        results: db.operation_results(),
    };
    let routes = discovery.routes.clone();
    control::catalog::routes(
        db.catalog(),
        db.catalog_admin(),
        routes.clone(),
        bind(discovery, Discovery::capabilities),
        db.account_batches(),
        wake_account(waiting),
    )
    .merge(control::dispatch::routes(
        db.routing(),
        bind(db.routing_admin(), storage::PgRoutingAdmin::update_dispatch),
        bind(db.pricing(), storage::PgPricing::update_factors),
        move |name: &str| routes.has_provider(name),
        bind(db.dispatch(), |dispatch, ()| async move {
            dispatch.refresh_candidates(true).await
        }),
    ))
    .merge(control::connectors::routes(
        bind(db.grok(), storage::PgGrok::grok_policy),
        bind(db.grok(), storage::PgGrok::set_grok_policy),
        bind(search, SearchConnector::execute),
    ))
    .merge(control::monitor::routes(
        bind(monitor, Monitor::report),
        bind(scheduling, Scheduling::apply),
        bind(db.governance(), |db, (cmd, id, models, at)| async move {
            db.sync_models(cmd, id, models, at).await
        }),
    ))
    .merge(control::transfers::routes(
        bind(db.resource_inventory(), |db, ()| async move {
            db.export_resources().await
        }),
        bind(imports.clone(), Imports::preview),
        bind(imports, Imports::apply),
        verification,
        bind((checks.clients.clone(), db.governance()), transfer::replace),
    ))
    .merge(control::proxies::routes(
        db.resource_inventory(),
        db.proxies(),
        bind(db.proxies(), storage::PgProxies::clear_limit),
        connections.as_ref().map(|c| {
            c.proxies
                .iter()
                .map(|(name, p)| (name.clone(), p.policy.groups.clone()))
                .collect()
        }),
    ))
    .merge(federation::checks::routes(
        bind(checks.clone(), Checks::supervise),
        bind(checks, Checks::refresh),
        bind(db.account_reports(), |db, id| async move {
            db.authorization_status(id).await
        }),
        bind(db.account_bindings(), |db, (actor, rev, id)| async move {
            db.revoke_authorization(actor, rev, id).await
        }),
        bind(binding, checks::DirectBinding::bind),
    ))
    .merge(federation::resets::routes(resets))
    .merge(bind_policies(db))
}

fn bind_policies(db: &PgPools) -> Router {
    control::defaults::routes(
        bind(db.routing_admin(), storage::PgRoutingAdmin::copy_group),
        bind(
            db.routing(),
            |db, ()| async move { db.routing_defaults().await },
        ),
        bind(db.routing_admin(), storage::PgRoutingAdmin::set_defaults),
    )
    .merge(control::costs::routes(
        bind(
            db.account_reports(),
            storage::PgAccountReports::account_policy,
        ),
        bind(db.governance(), transfer::save_policy),
        bind(db.account_reports(), |db, id| async move {
            db.cost_report(id).await
        }),
        bind(db.governance(), storage::PgGovernance::sample_costs),
        bind(db.governance(), storage::PgGovernance::reconcile_sample),
        bind(db.governance(), storage::PgGovernance::shadow),
    ))
}

pub(super) fn bind_pricing(db: &PgPools, models: routing::ModelRoutes) -> Router {
    use application::catalog::Availability as _;
    use routing::pricing::{Previews, Publication};
    let publication = Publication {
        catalog: db.catalog(),
        models: models.clone(),
        prices: db.pricing(),
    };
    let previews = Previews {
        catalog: db.catalog(),
        models: models.clone(),
        tariffs: db.tariffs(),
    };
    let platforms = models.clone();
    control::routing::routes(
        move |name| platforms.supports_platform(name),
        move |platform, alias| models.adapter_model(platform, alias),
        bind(db.routing_admin(), storage::PgRoutingAdmin::publish_routes),
        bind(
            db.routing(),
            |db, id| async move { db.group_policy(id).await },
        ),
    )
    .merge(control::pricing::routes(
        bind(publication, Publication::publish),
        bind(previews, Previews::preview),
    ))
    .merge(control::tariffs::routes(
        bind(
            db.tariffs(),
            |db, group| async move { db.tariff(group).await },
        ),
        bind(db.pricing(), storage::PgPricing::save_tariff),
    ))
}
