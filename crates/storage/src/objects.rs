use core_types::{InstantUtc, JobId, UserId};

pub enum Purpose {
    TemporaryUpload,
    JobOutput(JobId),
    SiteAsset,
    Backup,
}

pub enum Integrity {
    Pending,
    Verified,
    Invalid,
}

pub struct ObjectInfo {
    pub id: u64,
    pub owner: UserId,
    pub purpose: Purpose,
    pub media_type: String,
    pub length: u64,
    pub integrity: Integrity,
    pub retain_until: InstantUtc,
}

#[non_exhaustive]
pub struct AuthorizedObject {
    pub grant: access::Grant,
    pub info: ObjectInfo,
}

pub struct ObjectStore {
    pub purpose: Purpose,
    pub limit_bytes: u64,
}

pub struct BoundedStream {
    pub remaining: u64,
    pub chunk_limit: usize,
}

pub enum ObjectError {
    Denied,
    Missing,
    Expired,
    Invalid,
    Unavailable,
    TooLarge,
}

impl crate::PgStore {
    pub async fn authorize_object(
        &self,
        _grant: access::Grant,
        _id: u64,
        _purpose: Purpose,
    ) -> Result<AuthorizedObject, ObjectError> {
        todo!()
    }
}

impl ObjectStore {
    pub async fn open(&self, _object: AuthorizedObject) -> Result<BoundedStream, ObjectError> {
        todo!()
    }
}

impl BoundedStream {
    pub async fn next(&mut self) -> Result<Option<Box<[u8]>>, ObjectError> {
        todo!()
    }
}
