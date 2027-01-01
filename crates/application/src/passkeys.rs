use crate::{login::Outcome, write::Failure};
use access::Actor;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::future::Future;

pub struct Device {
    pub id: i64,
    pub name: String,
    pub rp: String,
    pub used_at: Option<DateTime<Utc>>,
}

pub struct Credential {
    pub device: Device,
    pub data: Value,
    pub revision: i64,
}

pub struct Ceremony {
    pub user_id: i64,
    pub generation: i64,
    pub revision: i64,
    pub state: Value,
}

pub fn device_name(name: String) -> Result<String, Failure> {
    if name.trim().is_empty() || name.len() > 128 {
        return Err(Failure::Invalid);
    }
    Ok(name)
}

pub struct Flow {
    pub id: String,
    pub options: Value,
}

pub trait Passkeys: Clone + Send + Sync + 'static {
    type Registration: Send;
    type Assertion: Send;

    fn devices(
        &self,
        user: i64,
    ) -> impl Future<Output = Result<(String, Vec<Device>), Failure>> + Send;
    fn register(
        &self,
        actor: &Actor,
        session: Vec<u8>,
    ) -> impl Future<Output = Result<Flow, Failure>> + Send;
    fn enroll(
        &self,
        actor: &Actor,
        session: Vec<u8>,
        flow: Vec<u8>,
        name: String,
        credential: Self::Registration,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn login(
        &self,
        name: String,
        terms: Option<String>,
    ) -> impl Future<Output = Result<Flow, Failure>> + Send;
    fn authenticate(
        &self,
        flow: Vec<u8>,
        credential: Self::Assertion,
    ) -> impl Future<Output = Result<Outcome, Failure>> + Send;
    fn edit(
        &self,
        user: i64,
        id: i64,
        name: Option<String>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
