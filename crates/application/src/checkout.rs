use crate::write::Failure;
use std::future::Future;

pub struct Authorization {
    pub url: String,
    pub browser: String,
}

pub struct Callback {
    pub state: Vec<u8>,
    pub browser: Vec<u8>,
    pub session: Option<Vec<u8>>,
    pub code: Option<String>,
}

pub trait BrowserCheckout: Clone + Send + Sync + 'static {
    fn start(
        &self,
        user: i64,
        order: i64,
        session: Option<Vec<u8>>,
    ) -> impl Future<Output = Result<Authorization, Failure>> + Send;
    fn finish(&self, callback: Callback) -> impl Future<Output = Result<i64, Failure>> + Send;
}
