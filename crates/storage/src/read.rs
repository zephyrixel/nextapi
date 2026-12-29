use crate::PgStore;
use access::ReadScope;
use core_types::{
    AccountId, Amount, AttemptId, CallId, Currency, GroupId, InstantUtc, Period, UserId,
};
use std::time::Duration;

pub struct Cursor {
    pub at: InstantUtc,
    pub id: u64,
    pub subject: UserId,
    pub scope_revision: u64,
    pub filter_revision: u64,
    pub as_of: InstantUtc,
}

pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<Cursor>,
    pub as_of: InstantUtc,
}

pub struct CallFilter {
    pub group: Option<GroupId>,
    pub model: Option<String>,
    pub period: Period,
    pub status: Option<BillingStatus>,
    pub limit: u32,
}

// User projections deliberately omit attempt IDs, internal causes and cost.
pub enum DeliveryStatus {
    Unsent,
    HeadersOnly,
    Bound,
    Ended,
}

pub enum BillingStatus {
    Unreserved,
    Held,
    Settled,
    Released,
    Review,
    HandedOff,
    Unknown,
}

pub struct CallView {
    pub id: CallId,
    pub model: String,
    pub delivery: DeliveryStatus,
    pub billing_status: BillingStatus,
    pub units: Option<Vec<ledger::Quantity>>,
    pub amount: Option<Amount>,
    pub currency: Currency,
    pub created_at: InstantUtc,
}

pub struct AttemptView {
    pub id: AttemptId,
    pub sequence: u32,
    pub account: AccountId,
    pub state: gateway::AttemptState,
    pub outcome: gateway::AttemptOutcome,
    pub cost: Option<Amount>,
}

pub struct DiagnosticView {
    pub call: CallView,
    pub attempts: Vec<AttemptView>,
    pub matched_rule: u64,
    pub exclusions: Vec<(AccountId, pool::Exclusion)>,
    pub stages: Vec<(String, Duration)>,
    pub review: Option<ReviewView>,
}

pub struct ReviewView {
    pub id: u64,
    pub reason: ledger::ReviewReason,
    pub created_at: InstantUtc,
    pub status: String,
}

pub enum ReadError {
    InvalidCursor,
    Denied,
    NotFound,
    Unavailable,
}

impl PgStore {
    pub async fn calls(
        &self,
        _scope: ReadScope,
        _filter: CallFilter,
        _cursor: Option<Cursor>,
    ) -> Result<Page<CallView>, ReadError> {
        todo!()
    }

    pub async fn call(&self, _scope: ReadScope, _call: CallId) -> Result<CallView, ReadError> {
        todo!()
    }

    pub async fn diagnostic(
        &self,
        _scope: ReadScope,
        _call: CallId,
    ) -> Result<DiagnosticView, ReadError> {
        todo!()
    }
}
