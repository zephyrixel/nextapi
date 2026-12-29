use core_types::{AccountId, InstantUtc};
use inference::Target;
use std::time::Duration;

pub enum ProbePurpose {
    Connectivity,
    Quota,
    ModelSync,
    Cost,
}

pub struct ProbeBudget {
    pub timeout: Duration,
    pub max_bytes: u64,
}

pub enum Reading {
    Reachable,
    Quantity { value: u64, unit: String },
    Models(Vec<String>),
    Unknown,
}

pub struct Sample {
    pub account: AccountId,
    pub purpose: ProbePurpose,
    pub reading: Reading,
    pub at: InstantUtc,
    pub expires_at: InstantUtc,
}

pub enum ProbeError {
    Denied,
    Unavailable,
    Timeout,
}

pub async fn observe(
    _target: &Target,
    _purpose: ProbePurpose,
    _budget: ProbeBudget,
) -> Result<Sample, ProbeError> {
    todo!()
}
