use crate::write::{AuthenticatedWrite, Failure};
use pool::resources::proxies::Route;
use std::future::Future;

pub struct Quality {
    pub name: String,
    pub samples: i64,
    pub succeeded: i64,
    pub p95: Option<i32>,
    pub linked: Vec<i64>,
}

pub trait Inventory: Clone + Send + Sync + 'static {
    fn routes(&self) -> impl Future<Output = Result<Vec<Route>, Failure>> + Send;
    fn quality(&self, names: &[String]) -> impl Future<Output = Result<Vec<Quality>, Failure>> + Send;
}

pub trait Commands: Clone + Send + Sync + 'static {
    fn save(&self, write: AuthenticatedWrite, route: Route, allowed: &[i64])
        -> impl Future<Output = Result<(), Failure>> + Send;
    fn delete(&self, write: AuthenticatedWrite, proxy: i64, revision: i64)
        -> impl Future<Output = Result<(), Failure>> + Send;
}

pub trait ModelLimits: Clone + Send + Sync + 'static {
    fn clear(&self, write: AuthenticatedWrite, account: i64, model: String)
        -> impl Future<Output = Result<(), Failure>> + Send;
}
