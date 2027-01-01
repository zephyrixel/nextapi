use crate::{Authority, Scope};
use core_types::{GrantId, InstantUtc, SessionId, UserId};

pub enum Assurance {
    SingleFactor,
    MultiFactor,
    Passkey,
}

pub enum SessionStatus {
    Pending,
    Active,
    Revoked,
    Expired,
}

pub struct Session {
    pub id: SessionId,
    pub user: UserId,
    pub status: SessionStatus,
    pub assurance: Assurance,
    pub verified_at: InstantUtc,
    pub step_up_at: Option<InstantUtc>,
    pub expires_at: InstantUtc,
    pub generation: u64,
}

pub enum PrincipalKind {
    Session(SessionId),
    Invocation(GrantId),
    RestrictedAdmin(GrantId),
    Mcp {
        delegation: GrantId,
        client: String,
        acting_for: UserId,
    },
}

#[non_exhaustive]
pub struct Principal {
    pub user: UserId,
    pub kind: PrincipalKind,
    pub scope: Scope,
    pub revision: u64,
    pub compliance_revision: u64,
    pub generation: u64,
    pub authenticated_at: InstantUtc,
    pub expires_at: InstantUtc,
    pub step_up_at: Option<InstantUtc>,
}

pub enum Entry {
    Browser,
    Inference,
    Administration,
    Mcp,
}

/// Ephemeral verification input. Deliberately opaque and non-printable.
#[allow(dead_code)]
pub struct Presented(Box<[u8]>);

impl Presented {
    pub fn new(input: Box<[u8]>) -> Self {
        Self(input)
    }
}

pub struct AuthContext {
    pub entry: Entry,
    pub at: InstantUtc,
    pub address: std::net::IpAddr,
    pub authority: Authority,
}

pub enum AuthError {
    Invalid,
    Expired,
    Revoked,
    BindingMismatch,
    AddressDenied,
    Throttled,
    Unavailable,
}

#[derive(Clone, Copy)]
pub struct ConsolePolicy {
    pub admin_only: bool,
    pub exempt_admin_control: bool,
}

impl ConsolePolicy {
    pub fn throttle(self, actor: &crate::Actor) -> Result<bool, crate::Denial> {
        if !actor.admin && self.admin_only {
            return Err(crate::Denial::OutsideScope);
        }
        Ok(!actor.admin || !self.exempt_admin_control)
    }

    pub fn admin(actor: &crate::Actor) -> Result<(), crate::Denial> {
        if actor.admin {
            Ok(())
        } else {
            Err(crate::Denial::OutsideScope)
        }
    }
}

const PASSWORD_LENGTH: std::ops::RangeInclusive<usize> = 12..=256;

pub fn valid_new_password(password: &str) -> bool {
    PASSWORD_LENGTH.contains(&password.len())
}

pub fn valid_presented_password(password: &str) -> bool {
    PASSWORD_LENGTH.contains(&password.len())
}
