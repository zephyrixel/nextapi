use crate::write::{AuthenticatedWrite, Failure};
use core_types::AccountId;
use pool::resources::checks::Status;
pub type BatchResults = Vec<(AccountId, Result<Status, Failure>)>;
pub struct Direct {
    pub id: i64,
    pub provider: String,
    pub material: serde_json::Value,
    pub session: Vec<u8>,
}

pub struct PolicyChange {
    pub write: AuthenticatedWrite,
    pub accounts: Vec<(AccountId, i64)>,
    pub proxy: Option<String>,
    pub seconds: Option<i32>,
    pub paused_until: Option<chrono::DateTime<chrono::Utc>>,
}

pub mod checks;
pub mod connectors;
pub mod transfer;
type Time = chrono::DateTime<chrono::Utc>;
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub struct Replacement {
    pub account: i64,
    pub revision: i64,
    pub provider: String,
    pub platform: String,
    pub sealed: Vec<u8>,
    pub expires: Time,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub headers: Value,
    pub enabled: bool,
    pub daily_samples: i32,
    pub upstream_rate: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authorization<M> {
    pub account_id: String,
    pub revision: String,
    pub provider: String,
    pub material: M,
}

pub struct Grant<M> {
    pub account: i64,
    pub revision: i64,
    pub provider: String,
    pub material: M,
}

pub fn replacements<M>(batch: Vec<Authorization<M>>) -> Result<Vec<Grant<M>>, Failure> {
    if !pool::resources::valid_batch_size(batch.len()) {
        return Err(Failure::Invalid);
    }
    let mut seen = std::collections::BTreeSet::new();
    batch
        .into_iter()
        .map(|input| {
            let account = positive(&input.account_id)?;
            if !seen.insert(account) {
                return Err(Failure::Invalid);
            }
            Ok(Grant {
                account,
                revision: positive(&input.revision)?,
                provider: input.provider,
                material: input.material,
            })
        })
        .collect()
}

pub fn receipt(invoice: &str, paid: &str) -> Result<core_types::Amount, Failure> {
    ledger::charge::usd(paid)
        .ok()
        .filter(|n| pool::resources::identifier(invoice) && n.atoms() >= 0)
        .ok_or(Failure::Invalid)
}

impl Policy {
    pub fn validate_rate(&self) -> Result<(), Failure> {
        ledger::charge::usd(&self.upstream_rate)
            .map(|_| ())
            .map_err(|_| Failure::Invalid)
    }
}

fn positive(value: &str) -> Result<i64, Failure> {
    value
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(Failure::Invalid)
}

pub fn sample_accounts(values: &[String]) -> Result<Vec<i64>, Failure> {
    if !pool::resources::valid_batch_size(values.len()) {
        return Err(Failure::Invalid);
    }
    values.iter().map(|s| positive(s)).collect()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shadow {
    pub name: String,
    pub quota_dimension: String,
    pub groups: Vec<String>,
}

impl Shadow {
    pub fn groups(&self) -> Result<Vec<i64>, Failure> {
        if !pool::resources::valid_shadow(&self.quota_dimension, self.groups.len()) {
            return Err(Failure::Invalid);
        }
        self.groups.iter().map(|s| positive(s)).collect()
    }
}
