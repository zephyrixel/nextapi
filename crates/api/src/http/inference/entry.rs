use super::{Credential, Error, socket::Frames};
use application::{invocations::Start, write::Failure};
use futures_util::future::BoxFuture;
use gateway::{
    Invoke,
    chat::Invocation,
    invoke::{
        delivery::DeliveryError,
        entry::{Scope, Source},
    },
};
use inference::intent::Intent;
use std::sync::Arc;
use tokio::sync::mpsc;
use wire::native::Input;

pub type Access = crate::http::Operation<(Source, Scope), Invocation>;

impl Credential {
    pub(super) fn source(&self, digest: Vec<u8>) -> Source {
        Source {
            digest,
            address: self.source,
            dedicated: self.dedicated,
        }
    }
    pub(in crate::http) async fn authenticate(
        &self,
        gate: &Access,
        scope: Scope,
    ) -> Result<Invocation, Error> {
        Ok(gate((self.source(self.digest.clone()), scope)).await?)
    }
}

type StartCall = dyn Fn(
        Start<Input>,
        Intent,
        Option<mpsc::Receiver<String>>,
    ) -> BoxFuture<'static, Result<(i64, Frames), DeliveryError>>
    + Send
    + Sync;
type Count =
    dyn Fn(Invoke, Input, Intent, bool) -> BoxFuture<'static, Result<u32, Failure>> + Send + Sync;

#[derive(Clone)]
pub struct Calls {
    pub(in crate::http) gate: Access,
    pub(in crate::http) start: Arc<StartCall>,
    pub(super) count: Arc<Count>,
}

impl Calls {
    pub fn new<F, C>(
        gate: Access,
        start: impl Fn(Start<Input>, Intent, Option<mpsc::Receiver<String>>) -> F
        + Send
        + Sync
        + 'static,
        count: impl Fn(Invoke, Input, Intent, bool) -> C + Send + Sync + 'static,
    ) -> Self
    where
        F: Future<Output = Result<(i64, Frames), DeliveryError>> + Send + 'static,
        C: Future<Output = Result<u32, Failure>> + Send + 'static,
    {
        Self {
            gate,
            start: Arc::new(move |s, i, a| Box::pin(start(s, i, a))),
            count: Arc::new(move |c, b, i, l| Box::pin(count(c, b, i, l))),
        }
    }
}
