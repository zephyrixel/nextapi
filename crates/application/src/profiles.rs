use std::future::Future;

use access::Actor;
use core_types::GroupId;

use crate::write::{Failure, WriteMeta};

pub struct ProfileField {
    pub id: Option<i64>,
    pub name: String,
    pub kind: String,
    pub position: i32,
    pub from_display_name: bool,
    pub revision: i64,
}
pub struct Attribute {
    pub user_id: i64,
    pub field_id: i64,
    pub value: Option<String>,
    pub revision: i64,
}
pub struct ScopedCandidate {
    pub account_id: i64,
    pub platform: String,
    pub proxy: Option<String>,
    pub active: i64,
    pub ceiling: i32,
}

pub trait Profiles: Clone + Send + Sync + 'static {
    fn fields(&self) -> impl Future<Output = Result<Vec<ProfileField>, Failure>> + Send;
    fn attributes(
        &self,
        users: &[i64],
    ) -> impl Future<Output = Result<Vec<Attribute>, Failure>> + Send;
    fn save(
        &self,
        actor: &Actor,
        write: WriteMeta,
        fields: Vec<ProfileField>,
        values: Vec<Attribute>,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait Candidates: Clone + Send + Sync + 'static {
    fn scoped(
        &self,
        actor: &Actor,
        group: GroupId,
        model: String,
    ) -> impl Future<Output = Result<Vec<ScopedCandidate>, Failure>> + Send;
}
