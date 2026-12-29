use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

pub enum Source {
    Environment,
    File(std::path::PathBuf),
}

pub enum Deployment {
    Production,
    IsolatedSimulation,
}

pub enum Purpose {
    Model,
    Payment,
    Identity,
    Mail,
    Object,
    Probe,
}

pub struct OutboundPolicy {
    pub purpose: Purpose,
    pub allowed_hosts: Vec<String>,
    pub proxies: Vec<u64>,
    pub redirect_limit: u8,
    pub timeout: Duration,
}

pub struct Budget {
    pub body_bytes: usize,
    pub concurrency: u32,
    pub queue: u32,
    pub deadline: Duration,
}

pub struct Budgets {
    pub consumption: Budget,
    pub callback: Budget,
    pub retrieval: Budget,
    pub control: Budget,
    pub diagnostics: Budget,
    pub relay: gateway::RelayBudget,
    pub database: storage::pg::StoreConfig,
    pub wait_subscriptions: usize,
}

pub struct Features {
    pub objects: bool,
    pub payments: bool,
    pub realtime: bool,
    pub mcp: bool,
}

pub struct Config {
    pub mode: Deployment,
    pub listen: SocketAddr,
    pub database_endpoint: String,
    pub wait_endpoint: String,
    pub public_origin: String,
    pub trusted_proxies: Vec<IpAddr>,
    pub allowed_origins: Vec<String>,
    pub outbound: Vec<OutboundPolicy>,
    pub budgets: Budgets,
    pub features: Features,
}

pub enum ConfigError {
    MissingDependency,
    InvalidOrigin,
    InvalidProxy,
    InvalidBudget,
    IncompatibleMode,
    InvalidPolicy,
}

pub fn load(_source: Source) -> Result<Config, ConfigError> {
    todo!()
}
