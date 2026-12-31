use crate::{Bridge, Input, Limits, Protocol, Transport};
use core_types::{AccountId, CapacityId, GroupId};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Platform {
    Openai,
    Claude,
    Gemini,
    Antigravity,
    Grok,
    Kimi,
    Zhipu,
    Deepseek,
    Minimax,
    OpencodeGo,
    OllamaCloud,
    Typesafe,
    CommandCode,
    Cline,
    Bedrock,
    Simulated,
    Compatible,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Antigravity => "antigravity",
            Self::Grok => "grok",
            Self::Kimi => "kimi",
            Self::Zhipu => "zhipu",
            Self::Deepseek => "deepseek",
            Self::Minimax => "minimax",
            Self::OpencodeGo => "opencode_go",
            Self::OllamaCloud => "ollama_cloud",
            Self::Typesafe => "typesafe",
            Self::CommandCode => "command_code",
            Self::Cline => "cline",
            Self::Bedrock => "bedrock",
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
            "antigravity" => Ok(Self::Antigravity),
            "grok" => Ok(Self::Grok),
            "kimi" => Ok(Self::Kimi),
            "zhipu" => Ok(Self::Zhipu),
            "deepseek" => Ok(Self::Deepseek),
            "minimax" => Ok(Self::Minimax),
            "opencode_go" => Ok(Self::OpencodeGo),
            "ollama_cloud" => Ok(Self::OllamaCloud),
            "typesafe" => Ok(Self::Typesafe),
            "command_code" => Ok(Self::CommandCode),
            "cline" => Ok(Self::Cline),
            "bedrock" => Ok(Self::Bedrock),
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
