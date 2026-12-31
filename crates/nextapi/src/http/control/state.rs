use crate::Services;
use axum::extract::FromRef;

macro_rules! states {
    ($($name:ident($ty:ty) => $field:ident;)+) => {$(
        pub struct $name(pub(crate) $ty);

        impl FromRef<Services> for $name {
            fn from_ref(app: &Services) -> Self {
                Self(app.$field.clone())
            }
        }
    )+};
}

states! {
    Catalog(storage::PgCatalog) => catalog;
    AccountBindings(storage::PgAccountBindings) => account_bindings;
    AccountBatches(storage::PgAccountBatches) => account_batches;
    Candidates(storage::PgCandidates) => candidates;
    CatalogAdmin(storage::PgCatalogAdmin) => catalog_admin;
    Pricing(storage::PgPricing) => pricing;
    ResourceInventory(storage::PgResourceInventory) => resource_inventory;
    Routing(storage::PgRouting) => routing;
    RoutingAdmin(storage::PgRoutingAdmin) => routing_admin;
    Tariffs(storage::PgTariffs) => tariffs;
    Waiting(std::sync::Arc<storage::RedisWaitRoom>) => waiting;
    Models(crate::routing::ModelRoutes) => model_routes;
    PersonalProfile(storage::PgPersonalProfile) => personal_profile;
    MailTemplates(storage::PgMailTemplates) => mail_templates;
    AffiliateRules(storage::PgAffiliateRules) => affiliate_rules;
    Payouts(storage::PgPayouts) => payouts;
    Announcements(storage::PgAnnouncements) => announcements;
    VoucherAdmin(storage::PgVoucherAdmin) => voucher_admin;
    Redemptions(storage::PgRedemptions) => redemptions;
    Subscriptions(storage::PgSubscriptions) => subscriptions;
    HardLimits(storage::PgHardLimits) => hard_limits;
    Delegations(storage::PgDelegations) => delegations;
    MemberAdmin(storage::PgMemberAdmin) => member_admin;
    ProfileFields(storage::PgProfileFields) => profile_fields;
    Promotions(storage::PgPromotions) => promotions;
    OperationCommands(storage::PgOperationCommands) => operation_commands;
    Rebuild(storage::PgRebuild) => rebuild;
    MetricsPolicy(storage::PgMetrics) => metrics;
    Telemetry(storage::PgTelemetry) => telemetry;
    SignalCommands(storage::PgSignals) => signals;
    ProxyCommands(storage::PgProxies) => proxies;
    Governance(storage::PgGovernance) => governance;
    Monitoring(storage::PgMonitoring) => monitoring;
    UserSignals(storage::PgUserSignals) => user_signals;
    TrafficReports(storage::PgTrafficReports) => traffic_reports;
    Reconciliation(storage::PgReconciliation) => reconciliation;
    AccountReports(storage::PgAccountReports) => account_reports;
    OperationResults(storage::PgOperationResults) => operation_results;
    Operations(storage::PgOperations) => operations;
    Overview(storage::PgOverview) => overview;
    Entitlements(storage::PgEntitlements) => entitlements;
    LoginBudget(std::sync::Arc<tokio::sync::Semaphore>) => login_budget;
    SiteOrigin(String) => origin;
}
