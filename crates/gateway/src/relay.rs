use core_types::AttemptId;
use inference::Event;
use std::time::Duration;

pub enum Delivery {
    Unsent,
    HeadersOnly,
    Bound(AttemptId),
    Ended,
}

pub struct DeliveryRecord {
    pub state: Delivery,
    pub source: Option<AttemptId>,
    /// Elapsed from request start. A heartbeat counts towards neither metric.
    pub first_business: Option<Duration>,
    pub first_text: Option<Duration>,
}

pub struct RelayBudget {
    pub pending_events: usize,
    pub pending_bytes: usize,
    pub max_event_bytes: usize,
    pub write_timeout: Duration,
}

pub enum WriteProgress {
    Headers,
    BusinessEvent,
    Closed,
}

pub enum SinkError {
    Closed,
    Timeout,
    Encoding,
    Backpressure,
}

pub trait Sink: Send {
    fn send(
        &mut self,
        event: Event,
    ) -> impl Future<Output = Result<WriteProgress, SinkError>> + Send;
}
