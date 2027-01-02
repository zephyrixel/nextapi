use crate::write::{AuthenticatedWrite, Failure};
use chrono::{DateTime, Utc};
use core_types::GroupId;
use std::future::Future;

pub struct Load {
    pub live_capacity: i64,
    pub active: i64,
    pub capacity: i64,
    pub healthy: i64,
    pub accounts: i64,
    pub users: i64,
    pub qps: f64,
}

impl Load {
    pub fn health_percent(&self) -> Option<i64> {
        (100 * self.healthy).checked_div(self.accounts)
    }
}

pub struct Sample {
    pub bucket: DateTime<Utc>,
    pub active: i64,
    pub capacity: i64,
    pub healthy: i64,
    pub accounts: i64,
}

pub struct Distribution {
    pub platform: String,
    pub model: String,
    pub requests: i64,
    pub failed: i64,
    pub under_100: i64,
    pub under_500: i64,
    pub under_2000: i64,
    pub longer: i64,
    pub pending: i64,
    pub tokens: Option<i64>,
    pub cost: Option<String>,
    pub writes: Option<i64>,
}

pub struct Event {
    pub at: DateTime<Utc>,
    pub source: String,
    pub event: String,
    pub resource: i64,
}

pub struct Events {
    pub last_sample: Option<DateTime<Utc>>,
    pub items: Vec<Event>,
}

impl Events {
    pub fn source(value: &str) -> Result<&str, Failure> {
        match value {
            "gateway" | "probe" | "maintenance" => Ok(value),
            _ => Err(Failure::Invalid),
        }
    }

    pub fn writer_fresh(&self, at: DateTime<Utc>) -> Option<bool> {
        self.last_sample
            .map(|sample| sample > at - chrono::Duration::minutes(6))
    }
}

pub trait Capacity: Clone + Send + Sync + 'static {
    fn load(
        &self,
        group: Option<GroupId>,
        realtime: &[(String, String)],
    ) -> impl Future<Output = Result<Load, Failure>> + Send;
}

pub trait Reports: Capacity {
    fn samples(
        &self,
        group: Option<GroupId>,
    ) -> impl Future<Output = Result<Vec<Sample>, Failure>> + Send;

    fn distribution(
        &self,
        group: Option<GroupId>,
    ) -> impl Future<Output = Result<Vec<Distribution>, Failure>> + Send;

    fn system_events(
        &self,
        source: Option<&str>,
        before: Option<DateTime<Utc>>,
    ) -> impl Future<Output = Result<Events, Failure>> + Send;
}

pub trait Settings: Clone + Send + Sync + 'static {
    fn disable_rule(
        &self,
        write: AuthenticatedWrite,
        rule: i64,
        expected: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn show_failures(
        &self,
        write: AuthenticatedWrite,
        show: bool,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
