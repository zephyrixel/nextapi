use super::{AuthenticatedWrite, Failure};
use serde::{Deserialize, Serialize};

pub const SEARCH_PROBE_LIMIT: i64 = 10;

pub enum SearchAction {
    Inspect,
    Probe(i64),
    Reset(AuthenticatedWrite),
}

pub struct Search {
    pub provider: String,
    pub group: i64,
    pub action: SearchAction,
}

pub struct Usage {
    pub quota: u32,
    pub used: i64,
}

#[derive(Serialize)]
pub struct Access {
    pub media: bool,
    pub team: bool,
    pub free_calls: Option<i32>,
    pub used: i64,
    pub reset_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    media: bool,
    team: Option<String>,
    free_calls: Option<i32>,
    #[serde(default)]
    reset: bool,
}

pub struct Change {
    pub write: AuthenticatedWrite,
    pub account: i64,
    pub media: bool,
    pub team: Option<Vec<u8>>,
    pub limit: Option<i32>,
    pub reset: bool,
}

impl Policy {
    pub fn change(
        self,
        write: AuthenticatedWrite,
        account: i64,
        digest: impl FnOnce(String) -> Vec<u8>,
    ) -> Result<Change, Failure> {
        if self.free_calls.is_some_and(|n| n < 0)
            || self
                .team
                .as_deref()
                .is_some_and(|t| t.is_empty() || t.trim() != t || t.len() > 128)
        {
            return Err(Failure::Invalid);
        }
        Ok(Change {
            write,
            account,
            media: self.media,
            team: self.team.map(digest),
            limit: self.free_calls,
            reset: self.reset,
        })
    }
}
