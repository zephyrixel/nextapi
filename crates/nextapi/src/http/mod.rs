pub mod assets;
pub mod control;
pub mod dto;
pub mod health;
pub mod identity;
pub mod inference;
pub mod mcp;
pub mod payment;

use crate::adapters::{ModelMaterials, RailInstances};
use axum::Router;
pub use inference::infer;
use std::sync::Arc;
use utoipa::openapi::OpenApi;

pub enum Connectors {
    Production(providers::ModelConnector<ModelMaterials>),
    Simulation(providers::simulated::SimulatedConnector),
}

pub struct Services {
    pub store: Arc<storage::PgStore>,
    pub waiting: Arc<storage::RedisWaitRoom>,
    pub models: Arc<Connectors>,
    pub rails: Arc<payments::Rail>,
    pub instances: Arc<RailInstances>,
    pub assets: Arc<assets::Manifest>,
}

pub fn routes(_services: Services) -> Router {
    todo!()
}

pub fn contract() -> OpenApi {
    use utoipa::OpenApi as _;
    control::ControlApi::openapi()
}
