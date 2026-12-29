//! Composition root. No service is started by this scaffold.
pub mod adapters;
pub mod bootstrap;
pub mod cli;
pub mod config;
pub mod http;
pub mod workers;

use config::Config;
use gateway::Clock;

pub struct Application {
    pub router: axum::Router,
    pub workers: workers::Supervisor,
}

pub enum StartupError {
    Config(config::ConfigError),
    Init(bootstrap::InitError),
    Dependency,
    InvalidCatalog,
}

pub async fn build(_config: Config, _clock: impl Clock) -> Result<Application, StartupError> {
    todo!()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Contract generation works without loading configuration or starting services.
    if std::env::args_os().skip(1).eq(["export-contract"]) {
        println!("{}", http::contract().to_json()?);
        return Ok(());
    }
    Err("only export-contract is available in the scaffold".into())
}
