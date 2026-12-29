use crate::{Principal, PrincipalKind, UserStatus};
use core_types::{
    AccountId, CallId, GrantId, GroupId, InstantUtc, JobId, OrderId, RefundId, SubscriptionId,
    UserId,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Read,
    List,
    Create,
    Update,
    Revoke,
    Delete,
    Export,
    SelfCheck,
    Consume,
    Retrieve,
    Cancel,
    PreviewRoute,
    SetPrice,
    Publish,
    Diagnose,
    ViewCost,
    Adjust,
    RequestRefund,
    ApproveRefund,
    Fulfill,
    ResolveReview,
    Delegate,
    Audit,
    Install,
    Backup,
}

pub enum ResourceId {
    User(UserId),
    Group(GroupId),
    Identity(GrantId),
    Account(AccountId),
    Call(CallId),
    Job(JobId),
    Object(u64),
    Order(OrderId),
    Refund(RefundId),
    Setting(String),
    Subscription(SubscriptionId),
    Site,
}

pub struct Resource {
    pub id: ResourceId,
    pub owner: Option<UserId>,
    pub group: Option<GroupId>,
    pub invocation: Option<GrantId>,
    pub revision: u64,
    pub requires_step_up: bool,
}

pub struct Scope {
    pub owners: Vec<UserId>,
    pub groups: Vec<GroupId>,
    pub actions: Vec<Action>,
    pub resources: Vec<ResourceId>,
}

pub struct Authority {
    pub user: UserId,
    pub status: UserStatus,
    pub scope: Scope,
    pub revision: u64,
    pub compliance_revision: u64,
    pub generation: u64,
    pub valid_until: InstantUtc,
}

#[non_exhaustive]
pub struct Grant {
    pub subject: UserId,
    pub kind: PrincipalKind,
    pub generation: u64,
    pub action: Action,
    pub scope: Scope,
    pub revision: u64,
    pub compliance_revision: u64,
    pub expires_at: InstantUtc,
    pub audit_id: u64,
}

#[non_exhaustive]
pub struct ReadScope {
    pub grant: Grant,
}

pub enum Denial {
    Unavailable,
    OutsideScope,
    Hidden,
    Revoked,
    Stale,
    Expired,
    StepUpRequired,
    ComplianceRequired,
}

pub fn authorize(
    _subject: &Principal,
    _action: Action,
    _resource: &Resource,
) -> Result<Grant, Denial> {
    todo!()
}

pub fn recheck(_grant: &Grant, _facts: &Authority, _at: InstantUtc) -> Result<(), Denial> {
    todo!()
}

pub fn read_scope(_grant: Grant) -> Result<ReadScope, Denial> {
    todo!()
}
