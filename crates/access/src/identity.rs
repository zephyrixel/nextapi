use crate::{AuditIntent, Authority};
use core_types::{GrantId, GroupId, InstantUtc, SessionId, UserId};

pub struct User {
    pub id: UserId,
    pub status: UserStatus,
    pub revision: u64,
    pub recovery: Vec<RecoveryMethod>,
}

pub enum UserStatus {
    Active,
    Suspended,
    Closed,
}

pub enum IdentitySource {
    Local,
    Github,
    Google,
    LinuxDo,
    WeChat,
    Oidc,
    DingTalk,
}

pub struct ExternalSubject {
    pub source: IdentitySource,
    pub issuer: String,
    pub subject: String,
}

pub enum RecoveryMethod {
    VerifiedAddress,
    Passkey,
    External(ExternalSubject),
}

pub struct RegistrationPolicy {
    pub open: bool,
    pub allowed_domains: Vec<String>,
    pub blocked_domains: Vec<String>,
    pub domain_limit: Option<u32>,
}

pub enum PendingIdentity {
    Verify(ExternalSubject),
    Bind {
        subject: ExternalSubject,
        owner: UserId,
    },
    Create(ExternalSubject),
    Expired,
}

pub enum IdentityRef {
    User(UserId),
    Session(SessionId),
    Grant(GrantId),
    External(ExternalSubject),
}

pub enum Change {
    Register(ExternalSubject),
    Bind(ExternalSubject),
    Unbind(ExternalSubject),
    RevokeSession(SessionId),
    RevokeGrant(GrantId),
    ChangeMembership { group: GroupId, active: bool },
    Suspend,
    Restore,
}

pub struct IdentityChange {
    pub subject: UserId,
    pub expected_revision: u64,
    pub change: Change,
    pub audit: AuditIntent,
}

pub struct DefaultGrantIntent {
    pub source_id: u64,
    pub user: UserId,
    pub group: GroupId,
    pub issued_at: InstantUtc,
}

pub struct IdentityResult {
    pub revision: u64,
    pub default_grant: Option<DefaultGrantIntent>,
}

pub enum ChangeError {
    Conflict,
    AlreadyBound,
    LastRecoveryMethod,
    Denied,
    CommitUnknown,
    Unavailable,
}

pub enum LookupError {
    NotFound,
    Unavailable,
}

pub trait IdentityStore: Send + Sync {
    fn apply(
        &self,
        change: IdentityChange,
    ) -> impl Future<Output = Result<IdentityResult, ChangeError>> + Send;
    fn load(
        &self,
        selector: IdentityRef,
    ) -> impl Future<Output = Result<Authority, LookupError>> + Send;
}
