use crate::write::{AuthenticatedWrite, Failure, WriteMeta};
use access::Actor;
use chrono::{DateTime, Utc};
use core_types::{GrantId, GroupId, UserId};
use std::future::Future;

type Time = DateTime<Utc>;

pub struct OpsPolicy {
    pub revision: i64,
    pub passive: bool,
    pub active: bool,
    pub retention_days: i32,
    pub slow_ms: i32,
    pub hidden_models: Vec<String>,
}

pub struct TrafficBucket {
    pub bucket: String,
    pub dimension: String,
    pub requests: i64,
    pub errors: i64,
    pub units: String,
    pub billed: String,
    pub max_ms: i64,
}

pub struct TrafficFilter<'a> {
    pub start: Time,
    pub end: Time,
    pub source: &'a str,
    pub dimension: &'a str,
    pub interval: &'a str,
    pub group: Option<GroupId>,
    pub users: Vec<UserId>,
    pub grants: Vec<GrantId>,
    pub raw: bool,
}

pub struct Cleanup {
    pub id: i64,
    pub cutoff: String,
    pub status: String,
    pub removed: i64,
    pub created_at: String,
}

pub struct CleanupPreview {
    pub buckets: i64,
    pub probes: i64,
    pub errors: i64,
}

pub struct ProbeTemplate {
    pub id: i64,
    pub name: String,
    pub seconds: i32,
    pub revision: i64,
    pub references: Vec<i64>,
}

pub struct ProbeEffect {
    pub id: i64,
    pub revision: i64,
    pub seconds: Option<i32>,
    pub eligible: bool,
}

pub struct Preference {
    pub enabled: bool,
    pub hour_utc: i32,
}

pub struct ReportDelivery {
    pub id: i64,
    pub kind: String,
    pub state: String,
    pub attempts: i32,
    pub created_at: String,
}

pub struct LogLevel {
    pub level: String,
    pub seconds: i32,
}

pub struct BackupStatus {
    pub online: bool,
    pub checked_at: Option<String>,
    pub request_id: Option<i64>,
    pub requested_at: Option<String>,
    pub phase: String,
    pub finished_at: Option<String>,
}

pub enum CleanupChange {
    Schedule(Time),
    Cancel(i64),
}

impl OpsPolicy {
    pub fn valid(&self) -> bool {
        self.hidden_models.len() <= 100
            && self.hidden_models.iter().all(|model| !model.is_empty() && model.len() <= 128)
    }
}

impl TrafficFilter<'_> {
    pub fn access(&self, actor: &Actor) -> Result<(bool, bool), Failure> {
        let global = actor.require("analytics").is_ok();
        let scoped = !global && actor.require("batch").is_ok();
        if !matches!(self.source, "active" | "passive")
            || !matches!(self.interval, "minute" | "hour" | "day" | "total")
            || !matches!(self.dimension, "model" | "user" | "grant" | "account" | "group" | "latency" | "error" | "matrix" | "summary")
            || self.users.len() > 100
            || self.grants.len() > 100
            || self.start >= self.end
            || self.end - self.start > chrono::Duration::days(31)
        {
            return Err(Failure::Invalid);
        }
        if !global && (self.source == "active" || self.raw || self.dimension == "account"
            || (!scoped && (self.dimension == "user" || !self.users.is_empty()))) {
            return Err(Failure::Forbidden);
        }
        Ok((global, scoped))
    }
}

pub trait Traffic: Clone + Send + Sync + 'static {
    fn traffic_buckets(&self, actor: &Actor, filter: TrafficFilter<'_>)
        -> impl Future<Output = Result<Vec<TrafficBucket>, Failure>> + Send;
}

pub trait Settings: Clone + Send + Sync + 'static {
    fn log_level(&self) -> impl Future<Output = Result<LogLevel, Failure>> + Send;
    fn backup_status(&self) -> impl Future<Output = Result<BackupStatus, Failure>> + Send;
    fn ops_policy(&self) -> impl Future<Output = Result<OpsPolicy, Failure>> + Send;
    fn cleanup_preview(&self, cutoff: Time) -> impl Future<Output = Result<CleanupPreview, Failure>> + Send;
    fn cleanup_tasks(&self) -> impl Future<Output = Result<Vec<Cleanup>, Failure>> + Send;
}

pub trait SettingsCommands: Clone + Send + Sync + 'static {
    fn set_log(&self, write: AuthenticatedWrite, level: Option<&str>, seconds: i32)
        -> impl Future<Output = Result<bool, Failure>> + Send;
    fn request_backup(&self, write: AuthenticatedWrite) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait Telemetry: Clone + Send + Sync + 'static {
    fn save_ops(&self, write: AuthenticatedWrite, expected: Option<i64>, policy: OpsPolicy) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn rebuild_minutes(&self, write: AuthenticatedWrite, from: Time, to: Time)
        -> impl Future<Output = Result<i64, Failure>> + Send;
    fn clean_usage(&self, write: AuthenticatedWrite, change: CleanupChange)
        -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait Reports: Clone + Send + Sync + 'static {
    fn report_settings(&self, user: i64) -> impl Future<Output = Result<(Preference, Vec<ReportDelivery>), Failure>> + Send;
}

pub trait ReportCommands: Clone + Send + Sync + 'static {
    fn change_report(&self, actor: &Actor, meta: WriteMeta, preference: Option<Preference>)
        -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait ReportResults: Clone + Send + Sync + 'static {
    fn replay_test_report(&self, actor: &Actor, meta: WriteMeta)
        -> impl Future<Output = Result<Option<i64>, Failure>> + Send;
}

pub trait ProbeTemplates: Clone + Send + Sync + 'static {
    fn templates(&self) -> impl Future<Output = Result<Vec<ProbeTemplate>, Failure>> + Send;
    fn probe_impact(&self, accounts: &[i64]) -> impl Future<Output = Result<Vec<ProbeEffect>, Failure>> + Send;
}

pub trait ProbeCommands: Clone + Send + Sync + 'static {
    fn save_template(&self, write: AuthenticatedWrite, existing: Option<(i64, i64)>, name: Option<String>, seconds: i32)
        -> impl Future<Output = Result<i64, Failure>> + Send;
    fn apply_template(&self, write: AuthenticatedWrite, template: i64, expected: i64, accounts: &[i64], revisions: &[i64])
        -> impl Future<Output = Result<i64, Failure>> + Send;
}
