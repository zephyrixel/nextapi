use crate::write::{AuthenticatedWrite, Failure};
use chrono::{DateTime, Utc};
use core_types::GroupId;
use std::future::Future;

pub struct Announcement {
    pub id: i64,
    pub group_id: Option<i64>,
    pub title: String,
    pub body: String,
    pub revision: i64,
    pub expires_at: DateTime<Utc>,
    pub seen: bool,
    pub readers: Option<i64>,
}

pub struct Publication {
    pub group: Option<GroupId>,
    pub title: String,
    pub body: String,
    pub expires: DateTime<Utc>,
    pub revision: Option<i64>,
}

impl Publication {
    pub fn published_revision(&self) -> i64 {
        self.revision.unwrap_or_default().saturating_add(1)
    }
}

pub fn validate_body(body: &str) -> Result<(), Failure> {
    if body.trim().is_empty() || body.len() > 8192 {
        return Err(Failure::Invalid);
    }
    Ok(())
}

pub trait BulletinBoard: Clone + Send + Sync + 'static {
    fn announcements(
        &self,
        user: i64,
        admin: bool,
    ) -> impl Future<Output = Result<Vec<Announcement>, Failure>> + Send;

    fn mark_read(
        &self,
        user: i64,
        id: i64,
        revision: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub trait Publish: Clone + Send + Sync + 'static {
    fn publish(
        &self,
        write: AuthenticatedWrite,
        target: Option<i64>,
        publication: Publication,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;

    fn withdraw(
        &self,
        write: AuthenticatedWrite,
        target: i64,
        revision: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
