//! Material for an account check. The generation identifies its lease.
use chrono::{DateTime, Utc};

pub struct Credential {
    pub account_id: i64,
    pub provider: String,
    pub sealed: Vec<u8>,
    pub generation: i64,
    pub expires_at: DateTime<Utc>,
}

pub struct Observation<'a> {
    pub origin: &'static str,
    pub status: &'static str,
    pub duration_ms: i32,
    pub proxy: Option<&'a str>,
    pub directory: &'static str,
    pub models: Option<&'a [String]>,
    pub native: Option<(&'a str, &'a str)>,
    pub quota_source: Option<&'static str>,
    pub quota: Option<(i32, Option<DateTime<Utc>>)>,
}
