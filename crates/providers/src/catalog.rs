use crate::ProbePurpose;
use inference::{AccessMode, Capabilities, Platform};

pub enum FieldType {
    Text,
    Choice(Vec<String>),
    Switch,
    Integer,
    ConfiguredStatus,
}

pub struct FieldSpec {
    pub name: String,
    pub field_type: FieldType,
    pub required: bool,
}

pub struct PlatformSpec {
    pub platform: Platform,
    pub access: AccessMode,
    pub models: Vec<String>,
    pub capabilities: Capabilities,
    pub fields: Vec<FieldSpec>,
    pub probes: Vec<ProbePurpose>,
}

pub struct PlatformCatalog {
    pub revision: u64,
    pub entries: Vec<PlatformSpec>,
}

pub fn specs() -> PlatformCatalog {
    todo!()
}
