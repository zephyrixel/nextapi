use super::{
    Delivery, DeliveryError, Driver, Error, Input, Intent, Invocation, Invoke, Result, mpsc,
};
use application::invocations::{self, Start};
use gateway::invoke::entry::{Scope, Source};
use std::sync::Arc;

#[derive(Clone)]
pub struct Access {
    pub admission: storage::PgAdmission,
    pub waiting: Arc<storage::RedisWaitRoom>,
}

async fn authorize(
    admission: &storage::PgAdmission,
    waiting: &storage::RedisWaitRoom,
    source: Source,
    scope: Scope,
) -> Result<Invocation> {
    let invocation = admission
        .authenticate(&source.digest, source.address, source.dedicated)
        .await?;
    let (category, limit) = scope.budget();
    waiting
        .throttle_subject(category, invocation.grant.get(), limit)
        .await?;
    Ok(invocation)
}

impl Access {
    pub async fn authorize(self, (source, scope): (Source, Scope)) -> Result<Invocation> {
        authorize(&self.admission, &self.waiting, source, scope).await
    }
}

#[derive(Clone)]
pub struct Usage {
    pub usage: storage::PgUsage,
    pub waiting: Arc<storage::RedisWaitRoom>,
}

impl Usage {
    pub async fn usage(self, source: Source) -> Result<invocations::Usage> {
        let snapshot = self
            .usage
            .grant_usage(&source.digest, source.address, source.dedicated)
            .await?;
        let (category, limit) = Scope::Discovery.budget();
        self.waiting
            .throttle_subject(category, snapshot.0.grant_id, limit)
            .await?;
        Ok(snapshot)
    }
}

impl Driver {
    pub async fn start(
        &self,
        start: Start<Input>,
        intent: Intent,
        audio: Option<mpsc::Receiver<String>>,
    ) -> Result<(i64, mpsc::Receiver<Delivery>), DeliveryError> {
        let Start {
            mut command,
            input,
            fallback,
            diagnostics,
        } = start;
        let request = self.request(input, intent);
        if let Some(alternate) = fallback {
            if !request.input.valid() {
                return Err(Error::Invalid.into());
            }
            let execution = &self.0.execution;
            command
                .fallback(&request, async {
                    authorize(
                        &execution.admission,
                        &execution.waiting,
                        alternate?,
                        Scope::Inference,
                    )
                    .await
                })
                .await?;
        }
        request.start(command, diagnostics, audio)
    }

    pub async fn count(
        &self,
        command: Invoke,
        input: Input,
        intent: Intent,
        local: bool,
    ) -> Result<u32> {
        self.request(input, intent).count(command, local).await
    }
}
