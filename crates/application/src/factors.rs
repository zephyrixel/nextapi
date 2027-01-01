use crate::write::Failure;
use access::Actor;
use std::future::Future;

pub struct Factor {
    pub user_id: i64,
    pub generation: i64,
    pub sealed: Vec<u8>,
    pub step: i64,
}

pub trait Sensitive: Clone + Send + Sync + 'static {
    fn sensitive(
        &self,
        actor: i64,
        code: Option<&str>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub trait Authenticator: Clone + Send + Sync + 'static {
    fn enabled(&self, actor: i64) -> impl Future<Output = Result<bool, Failure>> + Send;
    fn enroll(&self, actor: &Actor) -> impl Future<Output = Result<String, Failure>> + Send;
    fn configure(
        &self,
        actor: i64,
        code: &str,
        enable: bool,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
