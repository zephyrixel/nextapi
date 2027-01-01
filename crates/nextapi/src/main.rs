#[cfg(feature = "fixtures")]
mod adapters;
mod bootstrap;
mod cli;
mod composition;
mod config;
mod http;
mod integrations;
mod lifecycle;
mod mail;
mod media;
mod operations;
mod workers;

use composition::{Services, substate};

#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(problem) = cli::run().await {
        eprintln!("{problem}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

pub(crate) use runtime::{invoke, moderation, routing};
