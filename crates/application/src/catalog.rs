use crate::write::{AuthenticatedWrite, Failure};
use access::Actor;
use core_types::{AccountId, Amount, GroupId, UserId};
use pool::resources::Scheduling;
use std::future::Future;

pub struct Group {
    pub adapters: Vec<(String, String)>,
    pub display_upstream: Vec<String>,
    pub composite: bool,
    pub platform: String,
    pub id: i64,
    pub name: String,
    pub revision: i64,
    pub models: Vec<String>,
}
pub struct Account {
    pub direct: bool,
    pub parent_id: Option<i64>,
    pub quota_dimension: String,
    pub configured: bool,
    pub platform: String,
    pub id: i64,
    pub name: String,
    pub revision: i64,
    pub enabled: bool,
    pub ceiling: i32,
    pub groups: Vec<i64>,
    pub cost: String,
}
pub struct NewGroup {
    pub name: String,
    pub platform: String,
    pub models: Vec<String>,
    pub members: Vec<UserId>,
    pub mixed: bool,
    pub adapters: std::collections::BTreeMap<String, String>,
    pub display_upstream: Vec<String>,
}
pub struct Change {
    pub direct: bool,
    pub platform: Option<String>,
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub capacity: Option<i32>,
    pub groups: Option<Vec<GroupId>>,
    pub cost: Option<Amount>,
}
pub struct Snapshot {
    pub id: i64,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub ids: Vec<i64>,
    pub revisions: Vec<i64>,
}
pub trait Read: Clone + Send + Sync + 'static {
    fn groups(
        &self,
        id: Option<GroupId>,
    ) -> impl Future<Output = Result<Vec<Group>, Failure>> + Send;
    fn accounts(
        &self,
        id: Option<AccountId>,
    ) -> impl Future<Output = Result<Vec<Account>, Failure>> + Send;
}

pub trait Edit: Clone + Send + Sync + 'static {
    fn create_group(
        &self,
        write: AuthenticatedWrite,
        group: NewGroup,
    ) -> impl Future<Output = Result<GroupId, Failure>> + Send;
    fn save_account(
        &self,
        write: AuthenticatedWrite,
        existing: Option<(i64, i64)>,
        change: Change,
    ) -> impl Future<Output = Result<AccountId, Failure>> + Send;
}

pub trait Batches: Clone + Send + Sync + 'static {
    fn preview_schedule(
        &self,
        actor: &Actor,
        accounts: &[(AccountId, i64)],
        edit: Scheduling,
    ) -> impl Future<Output = Result<Snapshot, Failure>> + Send;
    fn schedule(
        &self,
        write: AuthenticatedWrite,
        id: i64,
        edit: Scheduling,
    ) -> impl Future<Output = Result<Snapshot, Failure>> + Send;
}

pub trait Availability: Clone + Send + Sync + 'static {
    fn group_platform(&self, platform: Option<&str>) -> bool;
    fn adapter_model(&self, adapter: &str, model: &str) -> bool;
    fn account_mode(&self, platform: &str, mode: &str) -> bool;
}

pub trait WakeAccount: Clone + Send + Sync + 'static {
    fn wake_account(&self, account: i64) -> impl Future<Output = ()> + Send;
}

impl<F, Fut> WakeAccount for F
where
    F: Fn(i64) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send,
{
    async fn wake_account(&self, account: i64) {
        self(account).await;
    }
}

pub struct Capability {
    pub platform: String,
    pub model: String,
    pub access_mode: &'static str,
    pub limit: u32,
    pub fallback: bool,
    pub billable: bool,
}

pub trait Capabilities: Clone + Send + Sync + 'static {
    fn capabilities(
        &self,
        user: i64,
        groups: &[i64],
        operation: &str,
        meter: ledger::MeterSpec,
    ) -> impl Future<Output = Result<Vec<Capability>, Failure>> + Send;
}

pub trait Management: Clone + Send + Sync + 'static {
    fn edit_group(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        expected: i64,
        name: Option<String>,
        sort: Option<i32>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn delete_group(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        expected: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn clear_transient(
        &self,
        write: AuthenticatedWrite,
        account: i64,
        expected: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
