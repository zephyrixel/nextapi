use pool::{CatalogScope, Revision, WaitError, WaitPlan, WaitRoom, WaitTicket, Wake};
use std::time::Instant;

#[allow(dead_code)]
pub struct RedisWaitRoom {
    client: ::redis::Client,
    subscription_limit: usize,
}

impl WaitRoom for RedisWaitRoom {
    async fn join(&self, _plan: WaitPlan) -> Result<WaitTicket, WaitError> {
        todo!()
    }

    async fn wait(&self, _ticket: &WaitTicket, _deadline: Instant) -> Result<Wake, WaitError> {
        todo!()
    }

    async fn leave(&self, _ticket: WaitTicket) -> Result<(), WaitError> {
        todo!()
    }
}

impl RedisWaitRoom {
    pub async fn connect(_endpoint: &str, _subscription_limit: usize) -> Result<Self, WaitError> {
        todo!()
    }

    pub async fn invalidate(
        &self,
        _scope: CatalogScope,
        _revision: Revision,
    ) -> Result<(), WaitError> {
        todo!()
    }
}
