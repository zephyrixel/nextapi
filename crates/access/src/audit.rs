use crate::{Action, Denial, ResourceId};
use core_types::{InstantUtc, UserId};
pub enum AuditResult {
    Allowed,
    Denied(Denial),
    Applied,
    Conflict,
}

pub struct AuditIntent {
    pub id: u64,
    pub actor: UserId,
    pub acting_for: Option<UserId>,
    pub action: Action,
    pub target: ResourceId,
    pub result: AuditResult,
    pub reason: String,
    pub revision: u64,
    pub at: InstantUtc,
}
