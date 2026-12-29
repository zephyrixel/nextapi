use commerce::{Instance, InstanceId, RailError};
use gateway::{Sink, SinkError, WriteProgress};
use inference::{Event, MaterialId, MaterialRef};
use providers::{AuthFailure, Material, MaterialSource, RefreshClaim};
use std::sync::Arc;
use storage::PgStore;

pub struct ModelMaterials {
    pub store: Arc<PgStore>,
}

impl MaterialSource for ModelMaterials {
    async fn resolve(
        &self,
        _reference: MaterialId,
        _revision: u64,
    ) -> Result<Material, AuthFailure> {
        todo!()
    }

    async fn claim(&self, _reference: MaterialRef) -> Result<RefreshClaim, AuthFailure> {
        todo!()
    }

    async fn commit(
        &self,
        _claim: RefreshClaim,
        _material: Material,
    ) -> Result<MaterialRef, AuthFailure> {
        todo!()
    }
}

pub struct RailInstances {
    pub store: Arc<PgStore>,
}

impl RailInstances {
    pub async fn load(&self, _id: InstanceId, _revision: u64) -> Result<Instance, RailError> {
        todo!()
    }
}

pub struct HttpSink {
    pub plan: wire::ReplyPlan,
    pub sender: tokio::sync::mpsc::Sender<wire::Frames>,
}

impl Sink for HttpSink {
    async fn send(&mut self, _event: Event) -> Result<WriteProgress, SinkError> {
        todo!()
    }
}

pub struct Cancellation {
    pub receiver: tokio::sync::watch::Receiver<bool>,
}

impl gateway::Cancel for Cancellation {
    async fn cancelled(&self) {
        todo!()
    }
}
