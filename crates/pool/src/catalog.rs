use crate::RouteRule;
use core_types::{AccountId, CapacityId, GroupId, UserId};
use inference::{AccessMode, Capabilities, MaterialRef, Platform, Protocol, ProxyPolicy};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Revision(pub u64);
pub struct Group {
    pub id: GroupId,
    pub models: Vec<String>,
    pub platforms: Vec<Platform>,
    pub fallback: Option<GroupId>,
    pub mixed: bool,
}

pub struct Channel {
    pub id: u64,
    pub group: GroupId,
    pub mapping: Vec<RouteRule>,
    pub policy: u64,
}

pub struct Account {
    pub id: AccountId,
    pub parent: Option<AccountId>,
    pub capacity: CapacityId,
    pub groups: Vec<GroupId>,
    pub platform: Platform,
    pub access: AccessMode,
    pub material: MaterialRef,
    pub protocols: Vec<Protocol>,
    pub capabilities: Capabilities,
    pub proxy: ProxyPolicy,
    pub enabled: bool,
    pub priority: u32,
    pub revision: Revision,
}

pub struct Capacity {
    pub id: CapacityId,
    pub limit: u32,
    pub strict: bool,
}

pub struct Proxy {
    pub id: u64,
    pub groups: Vec<GroupId>,
    pub enabled: bool,
}

pub struct CatalogScope {
    pub authority_revision: u64,
    pub actor: UserId,
    pub groups: Vec<GroupId>,
}

pub struct Snapshot {
    pub revision: Revision,
    pub groups: Vec<Group>,
    pub channels: Vec<Channel>,
    pub accounts: Vec<Account>,
    pub capacities: Vec<Capacity>,
    pub proxies: Vec<Proxy>,
}

pub enum Change {
    Group(Group),
    Channel(Channel),
    Account(Account),
    Proxy(Proxy),
    Capacity(Capacity),
}

pub struct RevisionPlan {
    pub base: Revision,
    pub changes: Vec<Change>,
}

pub enum Violation {
    OutOfScope,
    Unsupported,
    ProxyDenied,
    InvalidCapacity,
    FallbackCycle,
    DisabledReference,
}

pub struct Violations(pub Vec<Violation>);
pub enum CatalogError {
    Denied,
    RevisionMismatch,
    Unavailable,
}

pub fn validate(_change: Change, _current: &Snapshot) -> Result<RevisionPlan, Violations> {
    todo!()
}

pub trait CatalogStore: Send + Sync {
    fn snapshot(
        &self,
        scope: CatalogScope,
        revision: Option<Revision>,
    ) -> impl Future<Output = Result<Snapshot, CatalogError>> + Send;
}
