use std::future::Future;

use access::Actor;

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
impl ProfileField {
    pub fn valid_batch(fields: &[Self], values: &[Attribute]) -> bool {
        (1..=200).contains(&(fields.len() + values.len()))
    }

    pub fn accepts(kind: &str, value: &str) -> bool {
        match kind {
            "boolean" => value.parse::<bool>().is_ok(),
            "integer" => value.parse::<i64>().is_ok(),
            "text" => !value.trim().is_empty(),
            _ => false,
        }
    }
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
