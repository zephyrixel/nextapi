use crate::chat::{Proof, Usage};
use chrono::{DateTime, Utc};

pub struct Call {
    pub id: i64,
    pub model: String,
    pub meter: ::ledger::MeterSpec,
    pub state: String,
    pub amount: Option<String>,
    pub units: Option<i64>,
    pub input_units: Option<i64>,
    pub cached_input: Option<i64>,
    pub service_tier: Option<String>,
    pub bound: bool,
    pub ended: bool,
    pub created_at: DateTime<Utc>,
}

impl Call {
    /// A split records input as part of the total. Cached input is a subset, never a third charge.
    pub fn quantities(&self) -> Option<impl Iterator<Item = (&'static str, i64)>> {
        let total = self.units?;
        let (first, output) = match self.input_units {
            Some(input) => (
                ("input_tokens", input),
                Some(("output_tokens", total - input)),
            ),
            None => ((self.meter.name(), total), None),
        };
        Some(std::iter::once(first).chain(output))
    }
}

pub struct Attempt {
    pub id: i64,
    pub account_id: i64,
    pub ordinal: i64,
    pub acceptance: String,
    pub cause: Option<String>,
    pub cost: Option<String>,
    pub duration_ms: Option<i64>,
    pub first_output_ms: Option<i64>,
}
pub struct Review {
    pub call_id: i64,
    pub reason: String,
    pub created_at: DateTime<Utc>,
    pub resolved: bool,
    pub confirmed_units: Option<i64>,
    pub confirmed_input: Option<i64>,
    pub confirmed_cached_input: Option<i64>,
    pub confirmed_tier: Option<String>,
    pub requires_input: bool,
}
pub struct Diagnostic {
    pub call: Call,
    pub attempts: Vec<Attempt>,
    pub route: i64,
    pub excluded: Vec<i64>,
    pub review: Option<Review>,
}
#[derive(Default)]
pub struct Filter {
    pub from: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    pub group: Option<i64>,
    pub model: Option<String>,
    pub state: Option<String>,
    pub before: Option<(DateTime<Utc>, i64)>,
    pub limit: i64,
}

pub fn review_proof(decision: &str, units: Option<u32>, input: Option<u32>) -> Option<Proof> {
    match (decision, units) {
        ("not_accepted", None) if input.is_none() => Some(Proof::Rejected),
        ("complete", Some(total)) if input.is_none_or(|value| value <= total) => {
            Some(Proof::Complete(Usage {
                cache_written: None,
                cached_input: None,
                tier: None,
                total,
                input,
            }))
        }
        _ => None,
    }
}

pub fn review_evidence(evidence_ids: &[String], reason: &str) -> bool {
    !evidence_ids.is_empty()
        && evidence_ids.iter().all(|id| !id.trim().is_empty())
        && !reason.trim().is_empty()
}

pub struct ManagementCall {
    pub id: i64,
    pub user_id: i64,
    pub model: String,
    pub state: String,
    pub amount: Option<String>,
    pub dimension: String,
    pub units: Option<i64>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

pub struct GrantUsage {
    pub rates: Vec<GrantRate>,
    pub price_factor: String,
    pub rpm: i32,
    pub grant_id: i64,
    pub as_of: DateTime<Utc>,
    pub since: DateTime<Utc>,
    pub calls: i64,
    pub amount: String,
    pub limits: Vec<GrantLimit>,
}

pub type GrantLimit = (
    String,
    String,
    String,
    String,
    String,
    Option<DateTime<Utc>>,
);

pub type GrantRate = (
    String,
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    String,
);
