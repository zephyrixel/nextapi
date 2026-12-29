use crate::{AccessMode, Dimension, Input, OperationKind, Protocol, Transport, Unit};

use std::sync::Arc;

pub enum Feature {
    OrderedRoles,
    ToolCalls,
    ParallelTools,
    ToolNamespace,
    StructuredOutput,
    Cache,
    Media,
    Continuation,
    SourceMetadata,
    Reasoning,
    MultipleChoices,
    RealtimeTurns,
}

pub struct Direction {
    pub inbound: Protocol,
    pub outbound: Protocol,
}

pub struct Limits {
    pub input_bytes: u64,
    pub output_units: u64,
    pub tool_bytes: u64,
    pub choices: u32,
}

pub struct MeterSpec {
    pub dimension: Dimension,
    pub unit: Unit,
    pub included_in: Option<Dimension>,
    pub required: bool,
}

pub struct Requirements {
    pub operation: OperationKind,
    pub inbound: Protocol,
    pub transport: Transport,
    pub required: Vec<Feature>,
    pub optional_display: Vec<String>,
    pub metering: Vec<Dimension>,
}

pub struct Capability {
    pub operation: OperationKind,
    pub direction: Direction,
    pub inbound_transport: Transport,
    pub outbound_transport: Transport,
    pub access: AccessMode,
    pub features: Vec<Feature>,
    pub limits: Limits,
    pub meters: Vec<MeterSpec>,
}

pub struct Capabilities {
    pub revision: u64,
    pub offers: Vec<Arc<Capability>>,
}

/// The chosen offer retains its limits, access mode and metering semantics.
pub enum Bridge {
    Native(Arc<Capability>),
    Registered {
        offer: Arc<Capability>,
        omit_display: Vec<String>,
    },
}

pub enum Gap {
    Direction(Direction),
    Operation(OperationKind),
    Access(AccessMode),
    Transport(Transport),
    Missing(Feature),
    Meter(Dimension),
    SourceMismatch,
    LimitExceeded,
}

pub enum InvalidInput {
    UnsupportedRequiredField,
    ToolAssociation,
    InvalidMedia,
    InvalidLimit,
    Empty,
}

pub fn requirements(_input: &Input) -> Result<Requirements, InvalidInput> {
    todo!()
}

pub fn negotiate(_need: &Requirements, _offers: &Capabilities) -> Result<Bridge, Gap> {
    todo!()
}
