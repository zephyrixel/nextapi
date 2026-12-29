use crate::{Revision, Snapshot};
use core_types::{AccountId, GrantId, GroupId, InstantUtc, UserId};
use inference::{OperationKind, Platform, Protocol, Requirements, ResourceKind, Target};

pub struct Binding {
    pub platform: Platform,
    pub resource: ResourceKind,
    pub external_id: String,
    pub owner: UserId,
    pub invocation: GrantId,
    pub group: GroupId,
    pub operation: OperationKind,
    pub original_account: AccountId,
    pub revision: Revision,
    pub expires_at: InstantUtc,
}

pub struct Affinity {
    pub preferred: AccountId,
    pub expires_at: InstantUtc,
}

pub enum Pattern {
    Exact(String),
    Prefix(String),
}

pub struct RouteRule {
    pub id: u64,
    pub model: Pattern,
    pub endpoint: Option<Protocol>,
    pub priority: u32,
    pub mapped_model: String,
    pub platforms: Vec<Platform>,
}

pub struct RouteRequest {
    pub user: UserId,
    pub invocation: GrantId,
    pub group: GroupId,
    pub public_model: String,
    pub need: Requirements,
    pub binding: Option<Binding>,
    pub affinity: Option<Affinity>,
    pub at: InstantUtc,
}

pub struct Route {
    pub group: GroupId,
    pub channel: u64,
    pub rule: u64,
    pub revision: Revision,
    pub requested: String,
    pub display: String,
    pub mapped: String,
    pub candidates: Vec<Target>,
    pub affinity: Option<Affinity>,
}

pub enum NoRoute {
    UnknownModel,
    AmbiguousPlatform,
    InvalidBinding,
    NoCapability,
    ReauthorizeFallback(GroupId),
}

pub fn resolve(_request: &RouteRequest, _view: &Snapshot) -> Result<Route, NoRoute> {
    todo!()
}
