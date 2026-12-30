mod adapters;
mod bootstrap;
mod cli;
mod config;
pub mod http;
mod integrations;
mod workers;

use payments::simulated::Simulated;
use providers::simulated::SimulatedConnector;
use std::sync::Arc;
use storage::{PgStore, RedisWaitRoom};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

type Services = Arc<Application>;
pub struct Application {
    integrations: Option<integrations::Integrations>,
    store: PgStore,
    waiting: RedisWaitRoom,
    models: SimulatedConnector,
    rail: Simulated,
    origin: String,
    shutdown: CancellationToken,
    tasks: TaskTracker,
    login_budget: tokio::sync::Semaphore,
    lanes: http::AdmissionLanes,
    admission: Arc<tokio::sync::Semaphore>,
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(problem) = cli::run().await {
        eprintln!("{problem}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
