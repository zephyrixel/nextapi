#[cfg(feature = "fixtures")]
mod adapters;
mod bootstrap;
mod cli;
mod config;
pub mod http;
mod integrations;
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
    PgAdjustments, PgAdmission, PgAffiliates, PgAudit, PgCatalog, PgCommunity, PgEntitlements,
    PgGrok, PgIdentity, PgImageStores, PgLeases, PgLedger, PgMediaJobs, PgMembers, PgOperations,
    PgOrders, PgOutputBinding, PgOverview, PgPayments, PgRecovery, PgRefunds, PgReview,
    PgSettlement, PgStore, RedisWaitRoom,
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
    fn integrations(&self) -> Option<&integrations::Integrations> {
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
    audit: PgAudit,
    catalog: PgCatalog,
    community: PgCommunity,
    affiliates: PgAffiliates,
    entitlements: PgEntitlements,
    grok: PgGrok,
    ledger: PgLedger,
    members: PgMembers,
    operations: PgOperations,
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
    lanes: http::AdmissionLanes,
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
