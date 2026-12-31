#[cfg(feature = "fixtures")]
mod adapters;
mod bootstrap;
mod cli;
mod config;
pub mod http;
mod integrations;
mod invoke;
mod mail;
mod media;
mod moderation;
mod operations;
mod routing;
mod workers;

use std::sync::Arc;
#[cfg(feature = "fixtures")]
use storage::PgHoldChanges;
use storage::{
    PgAccountBatches, PgAccountBindings, PgAccountChecks, PgAccountEgress, PgAccountReports,
    PgAccounts, PgAdjustments, PgAdmission, PgAffiliateRules, PgAffiliates, PgAnnouncements,
    PgAudit, PgCandidates, PgCatalog, PgCatalogAdmin, PgCommunity, PgControl, PgDelegations,
    PgDispatch, PgEntitlements, PgFactors, PgGovernance, PgGrok, PgHardLimits, PgHealth,
    PgIdentity, PgImageStores, PgInferenceAccess, PgLeases, PgLedger, PgMailTemplates,
    PgManagement, PgManagementReports, PgMcp, PgMediaJobs, PgMemberAdmin, PgMembers, PgMetrics,
    PgModeration, PgMonitoring, PgOAuth, PgOperationCommands, PgOperationResults, PgOperations,
    PgOrders, PgOutputBinding, PgOverview, PgPayments, PgPayouts, PgPersonalProfile, PgPresence,
    PgPricing, PgProfileFields, PgPromotions, PgProviderObjects, PgProxies, PgRebuild,
    PgReconciliation, PgRecovery, PgRedemptions, PgRefunds, PgResets, PgResourceInventory,
    PgReview, PgRouting, PgRoutingAdmin, PgSearch, PgSettlement, PgSignals, PgSubscriptions,
    PgTariffs, PgTelemetry, PgTrafficReports, PgUsage, PgUserSignals, PgVoices, PgVoucherAdmin,
    ProxyRoutes, RedisWaitRoom,
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

type Services = Arc<Application>;
enum Deployment {
    Integration(Arc<integrations::Integrations>),
    #[cfg(feature = "fixtures")]
    Fixtures {
        models: providers::simulated::SimulatedConnector,
        rail: Box<payments::simulated::Simulated>,
    },
}

impl Application {
    fn integrations(&self) -> Option<&Arc<integrations::Integrations>> {
        match &self.deployment {
            Deployment::Integration(config) => Some(config),
            #[cfg(feature = "fixtures")]
            Deployment::Fixtures { .. } => None,
        }
    }
}

pub struct Application {
    deployment: Deployment,
    presence: PgPresence,
    resets: PgResets,
    search: PgSearch,
    health: PgHealth,
    accounts: PgAccounts,
    control: PgControl,
    dispatch: PgDispatch,
    factors: PgFactors,
    personal_profile: PgPersonalProfile,
    mail_templates: PgMailTemplates,
    affiliate_rules: PgAffiliateRules,
    payouts: PgPayouts,
    announcements: PgAnnouncements,
    voucher_admin: PgVoucherAdmin,
    redemptions: PgRedemptions,
    subscriptions: PgSubscriptions,
    hard_limits: PgHardLimits,
    delegations: PgDelegations,
    member_admin: PgMemberAdmin,
    profile_fields: PgProfileFields,
    promotions: PgPromotions,
    audit: PgAudit,
    catalog: PgCatalog,
    account_bindings: PgAccountBindings,
    account_checks: PgAccountChecks,
    account_egress: PgAccountEgress,
    account_batches: PgAccountBatches,
    candidates: PgCandidates,
    catalog_admin: PgCatalogAdmin,
    inference_access: PgInferenceAccess,
    pricing: PgPricing,
    proxy_routes: ProxyRoutes,
    resource_inventory: PgResourceInventory,
    routing: PgRouting,
    routing_admin: PgRoutingAdmin,
    tariffs: PgTariffs,
    community: PgCommunity,
    affiliates: PgAffiliates,
    entitlements: PgEntitlements,
    grok: PgGrok,
    ledger: PgLedger,
    members: PgMembers,
    operation_commands: PgOperationCommands,
    monitoring: PgMonitoring,
    user_signals: PgUserSignals,
    traffic_reports: PgTrafficReports,
    reconciliation: PgReconciliation,
    account_reports: PgAccountReports,
    operation_results: PgOperationResults,
    management_reports: PgManagementReports,
    operations: PgOperations,
    metrics: PgMetrics,
    rebuild: PgRebuild,
    telemetry: PgTelemetry,
    signals: PgSignals,
    proxies: PgProxies,
    management: PgManagement,
    governance: PgGovernance,
    moderation_store: PgModeration,
    overview: PgOverview,
    identity: PgIdentity,
    adjustments: PgAdjustments,
    orders: PgOrders,
    payments: PgPayments,
    refunds: PgRefunds,
    media_jobs: PgMediaJobs,
    image_stores: PgImageStores,
    admission: PgAdmission,
    leases: PgLeases,
    output_binding: PgOutputBinding,
    settlement: PgSettlement,
    review: PgReview,
    recovery: PgRecovery,
    oauth: PgOAuth,
    mcp: PgMcp,
    usage: PgUsage,
    provider_objects: PgProviderObjects,
    voices: PgVoices,
    #[cfg(feature = "fixtures")]
    hold_changes: PgHoldChanges,
    waiting: Arc<RedisWaitRoom>,
    model_routes: routing::ModelRoutes,
    origin: String,
    shutdown: CancellationToken,
    rejections: http::Rejections,
    tasks: TaskTracker,
    inflating: tokio::sync::Semaphore,
    downloads: Arc<tokio::sync::Semaphore>,
    login_budget: Arc<tokio::sync::Semaphore>,
    moderation: Arc<tokio::sync::Semaphore>,
    lanes: invoke::AdmissionLanes,
    admission_budget: Arc<tokio::sync::Semaphore>,
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(problem) = cli::run().await {
        eprintln!("{problem}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
