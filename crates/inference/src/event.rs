use crate::{Part, Prepared, Role, Target, ToolCallId};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Acceptance {
    NotSent,
    RejectedBeforeExecution,
    Accepted,
    Unknown,
}

pub enum Fault {
    Access,
    Capacity,
    Unsupported,
    InvalidRequest,
    PolicyBlocked,
    Transport,
    Protocol,
    Timeout,
    Upstream,
}

pub struct Failure {
    pub acceptance: Acceptance,
    pub fault: Fault,
    pub safe_hint: Option<String>,
    pub retry_after: Option<Duration>,
}

pub enum Dimension {
    Input,
    Output,
    Reasoning,
    CacheRead,
    CacheWrite,
    CacheStorage,
    Image { size: String },
    Video,
    SearchSuccess,
    Request,
    Audio,
    Speech,
}

pub enum Unit {
    Token,
    Image,
    Second,
    Millisecond,
    Character,
    Request,
    ByteSecond,
    TokenSecond,
}

pub enum MeterMode {
    Cumulative,
    Delta,
}

pub enum MeterSource {
    NativeUsage,
    VerifiedOutput,
    JobConfirmation,
    SessionCheckpoint,
}

pub struct MeterObservation {
    pub dimension: Dimension,
    pub unit: Unit,
    pub value: u64,
    pub mode: MeterMode,
    pub source: MeterSource,
    pub sequence: Option<u64>,
}

pub struct Position {
    pub choice: u32,
    pub item: Option<u32>,
    pub block: Option<u32>,
}

pub enum StopReason {
    Complete,
    Length,
    Tool,
    Blocked,
    Incomplete,
}

pub struct Terminal {
    pub response_model: Option<String>,
    pub confirmed_tier: Option<String>,
    pub reasons: Vec<(u32, StopReason)>,
    pub final_meters: Vec<MeterObservation>,
}

pub enum Event {
    Metadata {
        response_model: Option<String>,
        role: Option<Role>,
        position: Position,
    },
    Part {
        position: Position,
        content: Part,
    },
    TextDelta {
        position: Position,
        text: String,
    },
    ToolStart {
        position: Position,
        index: u32,
        id: ToolCallId,
        name: String,
    },
    ToolDelta {
        position: Position,
        index: u32,
        fragment: Box<[u8]>,
    },
    Meter(MeterObservation),
    Terminal(Terminal),
    Failure(Failure),
}

pub struct JobHandle {
    pub external_id: String,
    pub next_check: Duration,
}

pub enum Exchange<S> {
    Events(S),
    AcceptedJob(JobHandle),
}

pub trait EventSource: Send {
    fn next(&mut self) -> impl Future<Output = Result<Option<Event>, Failure>> + Send;
}

pub trait Connector: Send + Sync {
    type Source: EventSource;
    fn open(
        &self,
        target: Target,
        input: Prepared,
    ) -> impl Future<Output = Result<Exchange<Self::Source>, Failure>> + Send;
}
