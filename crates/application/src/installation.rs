//! Facts shared by installation, offline version reporting and release probes.
use semver::Version;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Installation {
    Empty,
    NeedsInit,
    Ready,
    Incompatible,
}

#[derive(Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    pub schema: i64,
    pub embedded_web: bool,
}

pub struct Candidate {
    pub path: String,
    pub release: Release,
    pub preflight: String,
}

impl Candidate {
    pub fn ready(&self, current: &Release, initialized: bool) -> bool {
        initialized && (!current.embedded_web || self.release.embedded_web)
    }
}

pub enum ProbeError {
    Missing,
    Execute,
    Failed,
    Metadata,
    Status,
}
