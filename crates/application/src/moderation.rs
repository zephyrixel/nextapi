use crate::write::{AuthenticatedWrite, Failure};
use gateway::moderation::{Configuration, EventSelection, RecordedEvent, Review};
use gateway::invoke::delivery::FailureCode;
use std::future::Future;

pub struct Scanner {
    pub name: String,
    pub engine: String,
    pub models: Vec<String>,
    pub images: bool,
}

pub struct Status {
    pub policy: Option<(i64, Configuration)>,
    pub scanners: Vec<Scanner>,
    pub available: usize,
}

pub trait Inspection: Clone + Send + Sync + 'static {
    fn status(&self, actor: i64, group: i64) -> impl Future<Output = Result<Status, FailureCode>> + Send;
    fn preview(&self, actor: i64, group: i64, sample: &str) -> impl Future<Output = Result<Vec<u32>, FailureCode>> + Send;
}

pub trait Detector: Clone + Send + Sync + 'static {
    fn check(&self, actor: i64, name: &str, model: &str) -> impl Future<Output = Result<i32, FailureCode>> + Send;
    fn publish(
        &self,
        actor: i64,
        write: AuthenticatedWrite,
        expected: Option<i64>,
        config: Configuration,
        replace: Option<Vec<String>>,
        remove: Option<u32>,
    ) -> impl Future<Output = Result<i64, FailureCode>> + Send;
}

pub trait Results: Clone + Send + Sync + 'static {
    fn replay(&self, write: &AuthenticatedWrite) -> impl Future<Output = Result<Option<i64>, Failure>> + Send;
}

pub trait Reviews: Clone + Send + Sync + 'static {
    fn events(&self, filter: EventSelection) -> impl Future<Output = Result<Vec<RecordedEvent>, Failure>> + Send;
    fn review(&self, write: AuthenticatedWrite, review: Review) -> impl Future<Output = Result<i64, Failure>> + Send;
}
