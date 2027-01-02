use crate::write::{AuthenticatedWrite, Failure};
use std::future::Future;

pub struct CreditOffer {
    pub remaining: u32,
    pub ticket: Option<String>,
}

impl CreditOffer {
    pub fn confirmation(ticket: &str, confirmed: bool) -> Result<(), Failure> {
        if confirmed && ticket.len() == 64 {
            Ok(())
        } else {
            Err(Failure::Invalid)
        }
    }

    pub fn confirm(&self, ticket: &str) -> Result<(), Failure> {
        if self.ticket.as_deref() == Some(ticket) {
            Ok(())
        } else {
            Err(Failure::Conflict)
        }
    }
}

/// A repeated claim can only read the outcome, including a pending review.
pub enum Claim {
    Redeem(i64),
    Replay(i64),
}

impl Claim {
    pub fn committed(id: i64, fresh: bool) -> Self {
        if fresh {
            Self::Redeem(id)
        } else {
            Self::Replay(id)
        }
    }
}

pub const UNCONFIRMED: &str = "review";

pub trait Credits: Clone + Send + Sync + 'static {
    fn credit(&self, account: i64) -> impl Future<Output = Result<CreditOffer, Failure>> + Send;
    fn redeem(
        &self,
        write: AuthenticatedWrite,
        account: i64,
        ticket: String,
    ) -> impl Future<Output = Result<String, Failure>> + Send;
}

pub struct ResetAuthorization {
    pub auth: crate::resources::checks::Credential,
    pub binding_id: i64,
}
