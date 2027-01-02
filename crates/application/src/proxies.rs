use crate::write::{AuthenticatedWrite, Failure};
use pool::resources::proxies::Route;
use std::future::Future;

use pool::resources::proxies::Quality;

pub trait Inventory: Clone + Send + Sync + 'static {
    fn routes(&self) -> impl Future<Output = Result<Vec<Route>, Failure>> + Send;
    fn quality(
        &self,
        names: &[String],
    ) -> impl Future<Output = Result<Vec<Quality>, Failure>> + Send;
}

pub trait Commands: Clone + Send + Sync + 'static {
    fn save(
        &self,
        write: AuthenticatedWrite,
        route: Route,
        allowed: &[i64],
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn delete(
        &self,
        write: AuthenticatedWrite,
        proxy: i64,
        revision: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
