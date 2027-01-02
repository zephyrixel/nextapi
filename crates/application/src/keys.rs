use crate::write::{AuthenticatedWrite, Failure};
use chrono::{DateTime, Utc};
use std::future::Future;

pub struct Grant {
    pub address_policy: Vec<String>,
    pub quota: Option<String>,
    pub id: i64,
    pub label: String,
    pub group_id: i64,
    pub active: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub revision: i64,
}

pub struct NewGrant {
    pub label: String,
    pub group: i64,
    pub expiry: Option<DateTime<Utc>>,
    pub quota: Option<core_types::Amount>,
    pub address_policy: Vec<String>,
}

pub struct GrantChange {
    pub address_policy: Option<Vec<String>>,
    pub quota: Option<Option<core_types::Amount>>,
    pub label: Option<String>,
    pub active: Option<bool>,
    pub group: Option<i64>,
    pub expiry: Option<Option<DateTime<Utc>>>,
    pub revoke: bool,
}

pub trait Keys: Clone + Send + Sync + 'static {
    fn keys(
        &self,
        user: i64,
        id: Option<i64>,
    ) -> impl Future<Output = Result<Vec<Grant>, Failure>> + Send;

    fn default_group(&self, user: i64) -> impl Future<Output = Result<i64, Failure>> + Send;

    fn create_key(
        &self,
        write: AuthenticatedWrite,
        grant: NewGrant,
        digest: &[u8],
    ) -> impl Future<Output = Result<(i64, bool), Failure>> + Send;

    fn change_key(
        &self,
        write: AuthenticatedWrite,
        grant: i64,
        revision: i64,
        change: GrantChange,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub fn member(actor: &access::Actor, groups: &[i64]) -> Result<i64, Failure> {
    let [group] = groups else {
        return Err(Failure::Denied);
    };
    actor.require_group(*group).map_err(|_| Failure::Forbidden)
}

impl GrantChange {
    pub fn revoke() -> Self {
        Self {
            address_policy: None,
            label: None,
            active: Some(false),
            group: None,
            expiry: None,
            quota: None,
            revoke: true,
        }
    }
}

pub async fn issue(
    keys: &impl Keys,
    write: AuthenticatedWrite,
    grant: NewGrant,
    digest: &[u8],
    delivery: String,
) -> Result<(Grant, Option<String>), Failure> {
    let user = write.actor;
    let (id, fresh) = keys.create_key(write, grant, digest).await?;
    let grant = keys
        .keys(user, Some(id))
        .await?
        .pop()
        .ok_or(Failure::Missing)?;
    Ok((grant, fresh.then_some(delivery)))
}

pub async fn initial_group(
    keys: &impl Keys,
    actor: &access::Actor,
    groups: &[i64],
) -> Result<i64, Failure> {
    if groups.is_empty() {
        keys.default_group(actor.id).await
    } else {
        member(actor, groups)
    }
}
