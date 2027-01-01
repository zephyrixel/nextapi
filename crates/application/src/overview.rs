use crate::write::Failure;
use core_types::UserId;
use std::future::Future;

#[derive(Clone, Copy)]
pub enum UsageScope {
    Member(UserId),
    Operations,
}

impl UsageScope {
    pub fn member(self) -> Option<UserId> {
        match self {
            Self::Member(user) => Some(user),
            Self::Operations => None,
        }
    }
}

pub struct Workspace<M, Q, U> {
    pub groups: M,
    pub platform_quotas: Q,
    pub usage: U,
}

pub struct Operations<U, A, C> {
    pub usage: U,
    pub accounts: A,
    pub cashflow: C,
}

pub struct UsageBucket {
    pub day: Option<String>,
    pub model: Option<String>,
    pub calls: i64,
    pub settled: i64,
    pub released: i64,
    pub reviews: i64,
    pub tokens: String,
    pub charge: String,
}

pub struct Member {
    pub id: i64,
    pub name: String,
    pub platform: String,
    pub rpm: i32,
    pub default_rpm: i32,
    pub price_factor: String,
}

pub struct ProviderActivity {
    pub id: i64,
    pub name: String,
    pub active: i64,
    pub capacity: i32,
    pub attempts: i64,
    pub rejected: i64,
    pub unknown: i64,
    pub p95_ms: Option<i64>,
    pub health: Option<String>,
    pub checked_at: Option<chrono::DateTime<chrono::Utc>>,
    pub units: String,
    pub cost: String,
}

pub struct PaymentTotals {
    pub currency: String,
    pub paid: i64,
    pub received: String,
    pub refunded: String,
}

pub struct UserSummary {
    pub id: i64,
    pub display_name: String,
    pub enabled: bool,
    pub revision: i64,
    pub groups: Vec<i64>,
    pub capacity: i32,
    pub rpm: i32,
}

pub type WorkspaceReport = Workspace<Vec<Member>, Vec<serde_json::Value>, Vec<UsageBucket>>;
pub type OperationsReport = Operations<Vec<UsageBucket>, Vec<ProviderActivity>, Vec<PaymentTotals>>;

/// Read models shared by console and delegated clients.
pub trait Reports: Clone + Send + Sync + 'static {
    fn workspace(
        &self,
        user: UserId,
        at: chrono::DateTime<chrono::Utc>,
    ) -> impl Future<Output = Result<WorkspaceReport, Failure>> + Send;

    fn operations(
        &self,
        at: chrono::DateTime<chrono::Utc>,
    ) -> impl Future<Output = Result<OperationsReport, Failure>> + Send;

    fn users(
        &self,
        group: Option<i64>,
        before: Option<i64>,
        name: Option<&str>,
    ) -> impl Future<Output = Result<Vec<UserSummary>, Failure>> + Send;

    fn activity(
        &self,
        at: chrono::DateTime<chrono::Utc>,
        accounts: &[i64],
    ) -> impl Future<Output = Result<Vec<ProviderActivity>, Failure>> + Send;
}

pub const USER_PAGE_LENGTH: usize = 50;

pub trait MemberReports: Clone + Send + Sync + 'static {
    fn user_groups(&self, user: i64) -> impl Future<Output = Result<Vec<Member>, Failure>> + Send;
    fn platform_quotas(
        &self,
        user: UserId,
    ) -> impl Future<Output = Result<Vec<serde_json::Value>, Failure>> + Send;
    fn member_details(
        &self,
        user: UserId,
    ) -> impl Future<Output = Result<UserSummary, Failure>> + Send;
}

pub trait UsageReports: Clone + Send + Sync + 'static {
    fn usage_buckets(
        &self,
        scope: UsageScope,
        at: chrono::DateTime<chrono::Utc>,
    ) -> impl Future<Output = Result<Vec<UsageBucket>, Failure>> + Send;

    fn management_usage(
        &self,
        user: Option<UserId>,
        before: Option<core_types::CallId>,
    ) -> impl Future<Output = Result<Vec<gateway::usage::ManagementCall>, Failure>> + Send;
}
