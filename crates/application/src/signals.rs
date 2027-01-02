use crate::write::{AuthenticatedWrite, Failure};
use access::Actor;
use chrono::{DateTime, Duration, Utc};
use core_types::{CallId, GrantId, GroupId, UserId};
use std::future::Future;

pub const BUCKET_MINUTES: i32 = 5;
pub const CAPACITY_RETENTION_DAYS: i32 = 7;

pub struct Notice {
    pub id: i64,
    pub call_id: i64,
    pub kind: String,
    pub created_at: DateTime<Utc>,
}

pub struct Signal {
    pub id: i64,
    pub kind: String,
    pub resource_id: i64,
    pub created_at: DateTime<Utc>,
}
pub struct Fault {
    pub call_id: i64,
    pub user_id: i64,
    pub grant_id: i64,
    pub group_id: i64,
    pub cause: String,
    pub duration_ms: i32,
    pub observed_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}
pub struct Rule {
    pub id: i64,
    pub group_id: i64,
    pub threshold: i32,
    pub muted_until: Option<DateTime<Utc>>,
    pub revision: i64,
}
pub struct RuleChange {
    pub existing: Option<(i64, i64)>,
    pub group_id: i64,
    pub threshold: i32,
    pub muted_until: Option<DateTime<Utc>>,
}

pub struct Alert {
    pub id: i64,
    pub rule_id: i64,
    pub group_id: i64,
    pub bucket: DateTime<Utc>,
    pub failures: i64,
    pub resolved_at: Option<DateTime<Utc>>,
}
pub struct Traffic {
    pub hour: DateTime<Utc>,
    pub requests: i64,
    pub failed: i64,
    pub p50_ms: Option<i64>,
    pub p95_ms: Option<i64>,
    pub p99_ms: Option<i64>,
}
pub struct Recent {
    pub call_id: i64,
    pub user_id: i64,
    pub grant_id: i64,
    pub model: String,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub amount: Option<String>,
    pub attempts: i64,
}
pub struct Availability {
    pub group_id: i64,
    pub at: DateTime<Utc>,
    pub healthy: i64,
    pub failed: i64,
    pub unknown: i64,
}

pub struct UserFailure {
    pub call_id: i64,
    pub observed_at: DateTime<Utc>,
    pub duration_ms: i32,
    pub category: String,
}

pub enum AlertAction {
    ResolveAlert,
    ResolveError,
    DeleteRule,
}

impl Availability {
    pub fn stale(&self, at: DateTime<Utc>) -> bool {
        self.at < at - Duration::minutes(10)
    }
}

pub struct TrafficReport {
    pub hours: Vec<Traffic>,
    pub calls: Vec<Recent>,
    pub faults: Vec<Fault>,
    pub total: i64,
    pub charged: String,
}

pub struct AlertReport {
    pub rules: Vec<Rule>,
    pub events: Vec<Alert>,
}

pub trait UserSignals: Clone + Send + Sync + 'static {
    fn notices(&self, owner: UserId) -> impl Future<Output = Result<Vec<Notice>, Failure>> + Send;
    fn signals(&self, user: UserId) -> impl Future<Output = Result<Vec<Signal>, Failure>> + Send;
    fn availability(
        &self,
        actor: &Actor,
    ) -> impl Future<Output = Result<Vec<Availability>, Failure>> + Send;
    fn user_failures(
        &self,
        owner: UserId,
        call: Option<CallId>,
    ) -> impl Future<Output = Result<Vec<UserFailure>, Failure>> + Send;
}

pub trait Monitoring: Clone + Send + Sync + 'static {
    fn traffic(
        &self,
        group: Option<GroupId>,
        user: Option<UserId>,
        grant: Option<GrantId>,
    ) -> impl Future<Output = Result<TrafficReport, Failure>> + Send;
    fn alerts(&self) -> impl Future<Output = Result<AlertReport, Failure>> + Send;
}

pub trait AlertCommands: Clone + Send + Sync + 'static {
    fn set_rule(
        &self,
        write: AuthenticatedWrite,
        rule: RuleChange,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn acknowledge(
        &self,
        write: AuthenticatedWrite,
        target: i64,
        action: AlertAction,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
