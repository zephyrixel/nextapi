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
    PgAccountReports, PgAdjustments, PgAdmission, PgAffiliateRules, PgAffiliates, PgAnnouncements,
    PgAudit, PgCatalog, PgCommunity, PgDelegations, PgEntitlements, PgGovernance, PgGrok,
    PgHardLimits, PgIdentity, PgImageStores, PgLeases, PgLedger, PgMailTemplates, PgManagement,
    PgManagementReports, PgMediaJobs, PgMemberAdmin, PgMembers, PgMetrics, PgMonitoring,
    PgOperationCommands, PgOperationResults, PgOperations, PgOrders, PgOutputBinding, PgOverview,
    PgPayments, PgPayouts, PgPersonalProfile, PgProfileFields, PgPromotions, PgProxies, PgRebuild,
    PgReconciliation, PgRecovery, PgRedemptions, PgRefunds, PgReview, PgSettlement, PgSignals,
    PgStore, PgSubscriptions, PgTelemetry, PgTrafficReports, PgUserSignals, PgVoucherAdmin,
    RedisWaitRoom,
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
    store: PgStore,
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
    #[cfg(feature = "fixtures")]
    hold_changes: PgHoldChanges,
    waiting: RedisWaitRoom,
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
