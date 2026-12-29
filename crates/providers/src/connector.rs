use crate::{MaterialSource, Network, PlatformCatalog, ResponseSource};
use inference::{Connector, Event, EventSource, Exchange, Failure, Prepared, Target};
use wire::Decoder;

pub struct ModelConnector<M> {
    pub network: Network,
    pub source: M,
    pub catalog: PlatformCatalog,
}

pub struct ProviderEvents {
    pub response: ResponseSource,
    pub decoder: Decoder,
}

impl EventSource for ProviderEvents {
    async fn next(&mut self) -> Result<Option<Event>, Failure> {
        todo!()
    }
}

impl<M: MaterialSource> Connector for ModelConnector<M> {
    type Source = ProviderEvents;
    async fn open(
        &self,
        _target: Target,
        _input: Prepared,
    ) -> Result<Exchange<Self::Source>, Failure> {
        todo!()
    }
}
