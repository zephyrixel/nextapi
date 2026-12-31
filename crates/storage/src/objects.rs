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
