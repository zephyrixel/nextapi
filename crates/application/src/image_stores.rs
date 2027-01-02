use crate::write::{Failure, WriteMeta};
use access::Actor;
use std::future::Future;

pub struct Profile {
    pub id: i64,
    pub name: String,
    pub retention_hours: i32,
    pub active: bool,
    pub objects: i64,
}

pub enum Selection {
    Create { name: String, retention_hours: i32 },
    Activate(i64),
}

impl Selection {
    pub fn target(&self) -> Option<i64> {
        match self {
            Self::Create { .. } => None,
            Self::Activate(id) => Some(*id),
        }
    }
}

pub trait Profiles: Clone + Send + Sync + 'static {
    fn probe(&self) -> impl Future<Output = Result<(), Failure>> + Send;
    fn list(&self) -> impl Future<Output = Result<Vec<Profile>, Failure>> + Send;
}

pub trait Change: Clone + Send + Sync + 'static {
    fn activate_store(
        &self,
        actor: &Actor,
        meta: WriteMeta,
        selection: Selection,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn retire_store(
        &self,
        actor: &Actor,
        meta: WriteMeta,
        id: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
