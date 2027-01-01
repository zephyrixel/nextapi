#[cfg(feature = "fixtures")]
mod adapters;
mod bootstrap;
mod cli;
mod composition;
mod config;
mod http;
mod integrations;
mod invoke;
mod lifecycle;
mod mail;
mod media;
mod moderation;
mod operations;
mod routing;
mod workers;

use composition::{Deployment, Services, substate};

#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(problem) = cli::run().await {
        eprintln!("{problem}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
