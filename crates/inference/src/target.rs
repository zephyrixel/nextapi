use crate::{Bridge, Gap, Input, Limits, Protocol, Transport};
use core_types::{AccountId, CapacityId, GroupId};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Platform {
    Openai,
    Claude,
    Gemini,
    Simulated,
    Compatible,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Simulated => "simulated",
            Self::Compatible => "compatible",
        }
    }
}

impl std::str::FromStr for Platform {
    type Err = ();
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "openai" => Ok(Self::Openai),
            "claude" => Ok(Self::Claude),
            "gemini" => Ok(Self::Gemini),
            "simulated" => Ok(Self::Simulated),
            "compatible" => Ok(Self::Compatible),
            _ => Err(()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessMode {
    Direct,
    Delegated,
    ServiceIdentity,
    Vertex,
    Bedrock,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MaterialId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MaterialRef {
    pub identity: MaterialId,
    pub revision: u64,
}

pub enum ProxyPolicy {
    Direct,
    Required(u64),
    ApprovedFallback(Vec<u64>),
}

pub struct Target {
    pub group: GroupId,
    pub account: AccountId,
    pub capacity: CapacityId,
    pub material: MaterialRef,
    pub platform: Platform,
    pub access: AccessMode,
    pub proxy: ProxyPolicy,
    pub protocol: Protocol,
    pub transport: Transport,
    pub upstream_model: String,
    pub revision: u64,
}

#[non_exhaustive]
pub struct Prepared {
    pub original: Input,
    pub bridge: Bridge,
    pub budget: Limits,
    pub permitted_extensions: Vec<String>,
}

pub fn prepare(_input: &Input, _target: &Target, _bridge: Bridge) -> Result<Prepared, Gap> {
    todo!()
}
