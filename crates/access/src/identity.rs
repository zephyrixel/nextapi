use crate::Denial;
use core_types::UserId;

pub struct Actor {
    pub avatar: Option<String>,
    pub id: i64,
    pub name: String,
    pub display_name: Option<String>,
    pub password_generation: i64,
    pub revision: i64,
    pub admin: bool,
    pub scopes: Vec<String>,
    pub batch_groups: Vec<i64>,
    pub review_groups: Vec<i64>,
    pub order_instances: Vec<i64>,
    pub reconciliation_owners: Vec<i64>,
    pub setting_sections: Vec<String>,
    pub groups: Vec<i64>,
}

impl Actor {
    pub fn require(&self, action: &str) -> Result<(), Denial> {
        if self.admin || self.scopes.iter().any(|s| s == action) {
            Ok(())
        } else {
            Err(Denial::OutsideScope)
        }
    }
}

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
