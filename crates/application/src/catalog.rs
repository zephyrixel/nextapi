use crate::write::{AuthenticatedWrite, Failure};
use access::Actor;
use core_types::{AccountId, Amount, GroupId, UserId};
use pool::resources::Scheduling;
use std::future::Future;

type Time = chrono::DateTime<chrono::Utc>;

pub struct Group {
    pub sort_order: i32,
    pub created_at: Time,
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
    pub created_at: Time,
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
#[derive(Default)]
pub struct Filter {
    pub id: Option<i64>,
    pub group: Option<i64>,
    pub model: Option<String>,
    pub enabled: Option<bool>,
    pub from: Option<Time>,
    pub until: Option<Time>,
    pub after_order: Option<i32>,
    pub before: Option<(Time, i64)>,
    pub limit: i64,
}

impl Filter {
    fn one(id: i64) -> Self {
        Self {
            id: Some(id),
            limit: 1,
            ..Self::default()
        }
    }
}

pub trait Read: Clone + Send + Sync + 'static {
    fn groups(&self, filter: Filter) -> impl Future<Output = Result<Vec<Group>, Failure>> + Send;
    fn accounts(
        &self,
        filter: Filter,
    ) -> impl Future<Output = Result<Vec<Account>, Failure>> + Send;

    fn group(&self, id: GroupId) -> impl Future<Output = Result<Group, Failure>> + Send {
        async move {
            self.groups(Filter::one(id.get()))
                .await?
                .pop()
                .ok_or(Failure::Missing)
        }
    }

    fn account(&self, id: AccountId) -> impl Future<Output = Result<Account, Failure>> + Send {
        async move {
            self.accounts(Filter::one(id.get()))
                .await?
                .pop()
                .ok_or(Failure::Missing)
        }
    }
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
    fn platform(&self, platform: Option<&str>) -> pool::resources::Platform;
    fn adapter_model(&self, adapter: &str, model: &str) -> bool;
}

/// Notify waiters after an account change or the release of a review lease.
pub type WakeAccount =
    std::sync::Arc<dyn Fn(i64) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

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

pub fn multiplier(value: &str) -> Result<Amount, Failure> {
    ledger::charge::usd(value)
        .ok()
        .filter(|n| (0..=100_000_000).contains(&n.atoms()))
        .ok_or(Failure::Invalid)
}

impl NewGroup {
    pub fn validate(self, directory: &impl Availability) -> Result<Self, Failure> {
        if self.members.is_empty()
            || !pool::resources::valid_group_models(
                self.mixed,
                Some(&self.platform),
                &self.models,
                &self.display_upstream,
                &self.adapters,
                |adapter, model| directory.adapter_model(adapter, model),
            )
        {
            return Err(Failure::Denied);
        }
        Ok(self)
    }
}

impl Change {
    pub fn scheduling(self) -> Result<Scheduling, Failure> {
        let schedule = Scheduling {
            enabled: self.enabled,
            ceiling: self.capacity,
        };
        if self.name.is_some() || self.groups.is_some() || self.cost.is_some() || !schedule.valid()
        {
            return Err(Failure::Denied);
        }
        Ok(schedule)
    }

    pub async fn apply(
        self,
        write: AuthenticatedWrite,
        existing: (i64, i64),
        edit: &impl Edit,
        catalog: &impl Read,
        wake: &WakeAccount,
    ) -> Result<Account, Failure> {
        let id = edit.save_account(write, Some(existing), self).await?;
        let account = catalog.account(id).await?;
        wake(id.get()).await;
        Ok(account)
    }
}

pub async fn apply_schedule(
    batches: &impl Batches,
    wake: &WakeAccount,
    write: AuthenticatedWrite,
    expected: i64,
    snapshot: i64,
    edit: Scheduling,
) -> Result<Vec<(i64, i64)>, Failure> {
    if write.revision != expected {
        return Err(Failure::Stale);
    }
    let batch = batches.schedule(write, snapshot, edit).await?;
    let mut applied = Vec::with_capacity(batch.ids.len());
    for (id, revision) in batch.ids.into_iter().zip(batch.revisions) {
        wake(id).await;
        applied.push((id, revision + 1));
    }
    Ok(applied)
}
