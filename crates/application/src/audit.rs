use crate::write::{AuthenticatedWrite, Failure};
use access::Actor;
use chrono::{DateTime, Utc};
use std::future::Future;

pub struct Entry {
    pub id: i64,
    pub actor: Option<i64>,
    pub action: String,
    pub subject: i64,
    pub created_at: DateTime<Utc>,
}

pub struct Retention {
    pub revision: String,
    pub retention_days: Option<i32>,
}

pub trait Audit: Clone + Send + Sync + 'static {
    fn audit_entries(
        &self,
        before: Option<i64>,
        id: Option<i64>,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<Entry>, Failure>> + Send;
    fn audit_policy(&self) -> impl Future<Output = Result<Retention, Failure>> + Send;
    fn confirmation(
        &self,
        actor: i64,
        digest: &[u8],
    ) -> impl Future<Output = Result<Option<DateTime<Utc>>, Failure>> + Send;
    fn save_audit_policy(
        &self,
        write: AuthenticatedWrite,
        policy: Retention,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn confirm_notice(
        &self,
        actor: &Actor,
        digest: &[u8],
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
