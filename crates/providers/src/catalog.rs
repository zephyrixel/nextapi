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

/// Protocol offers are platform ceilings. Only the live grant, explicit
/// alias map, account policy and current prices make a model discoverable.
pub fn specs() -> PlatformCatalog {
    use crate::oauth::Platform::*;
    use inference::{
        Capability, Direction, Feature, OperationKind as Op, Protocol as Wire, Transport as Tx,
    };
    let mut entries = Vec::new();
    for p in [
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
    ] {
        let Some(platform) = p.upstream().and_then(|s| s.parse().ok()) else {
            continue;
        };
        let access = match p {
            Bedrock => AccessMode::Bedrock,
            Kimi | Zhipu | Deepseek | Minimax | OpencodeGo | OllamaCloud | Typesafe
            | CommandCode | Cline => AccessMode::Direct,
            _ => AccessMode::Delegated,
        };
        let mut offers = Vec::new();
        for (name, operation, inbound) in [
            ("chat", Op::Generate, Wire::Chat),
            ("responses", Op::Generate, Wire::Responses),
            ("messages", Op::Generate, Wire::Messages),
            ("generateContent", Op::Generate, Wire::Gemini),
            ("embeddings", Op::Embed, Wire::Chat),
            ("images", Op::Media, Wire::Media),
            ("systemone", Op::Generate, Wire::SystemOne),
            ("interactions", Op::Generate, Wire::Gemini),
            ("cachedContents", Op::Resource, Wire::Gemini),
            ("alpha_search", Op::Search, Wire::Responses),
            ("web_search", Op::Search, Wire::Responses),
            ("x_search", Op::Search, Wire::Responses),
            ("video", Op::Media, Wire::Media),
            ("tts", Op::Media, Wire::Media),
            ("stt", Op::Media, Wire::Media),
            ("realtime", Op::Realtime, Wire::Realtime),
        ] {
            let Some(protocol) = crate::connector::Protocol::resolve(p, name) else {
                continue;
            };
            let outbound = match (p, protocol) {
                (Antigravity, _) => Wire::Gemini,
                (_, crate::connector::Protocol::GeminiChat) => Wire::Chat,
                _ => inbound,
            };
            let transports: &[_] = match name {
                "chat" | "responses" | "messages" | "generateContent" => &[Tx::Http, Tx::Sse],
                "stt" => &[Tx::Multipart],
                "realtime" => &[Tx::WebSocket],
                _ => &[Tx::Http],
            };
            for &transport in transports {
                let features = match name {
                    "chat" | "messages" | "responses" => {
                        vec![Feature::ToolCalls, Feature::ParallelTools]
                    }
                    "interactions" => vec![Feature::Continuation],
                    "cachedContents" => vec![Feature::Cache],
                    "web_search" | "x_search" | "alpha_search" => vec![Feature::SourceMetadata],
                    "realtime" => vec![Feature::RealtimeTurns],
                    _ => vec![],
                };
                offers.push(std::sync::Arc::new(Capability {
                    operation,
                    direction: Direction { inbound, outbound },
                    inbound_transport: transport,
                    outbound_transport: if p == Bedrock && transport == Tx::Sse {
                        Tx::EventStream
                    } else {
                        transport
                    },
                    access,
                    features,
                    limits: inference::Limits {
                        input_bytes: wire::chat::LIMITS.total_bytes as u64,
                        output_units: u32::MAX.into(),
                        tool_bytes: wire::chat::LIMITS.tool_bytes as u64,
                        choices: 1,
                    },
                    meters: meter_specs(name),
                }));
            }
        }
        let mut fields = Vec::new();
        let modes: &[&str] = match p {
            Kimi | Zhipu | Minimax => &["payg", "coding"],
            OpencodeGo => &["go", "zen"],
            OllamaCloud => &["legacy", "credits"],
            _ => &[],
        };
        if !modes.is_empty() {
            fields.push(FieldSpec {
                name: "mode".into(),
                field_type: FieldType::Choice(modes.iter().map(|s| s.to_string()).collect()),
                required: true,
            })
        }
        if matches!(p, Bedrock | Antigravity) {
            fields.push(FieldSpec {
                name: if p == Bedrock { "region" } else { "project" }.into(),
                field_type: FieldType::Text,
                required: true,
            })
        }
        let mut probes = vec![ProbePurpose::Connectivity, ProbePurpose::ModelSync];
        if !matches!(p, Bedrock | Gemini | Claude | Antigravity) {
            probes.push(ProbePurpose::Quota)
        }
        entries.push(PlatformSpec {
            platform,
            access,
            models: vec![],
            capabilities: Capabilities {
                revision: 1,
                offers,
            },
            fields,
            probes,
        });
    }
    PlatformCatalog {
        revision: 1,
        entries,
    }
}

fn meter_specs(operation: &str) -> Vec<inference::MeterSpec> {
    use inference::{Dimension as D, MeterSpec, Unit as U};
    let required = |dimension, unit| MeterSpec {
        dimension,
        unit,
        included_in: None,
        required: true,
    };
    vec![match operation {
        "alpha_search" | "web_search" | "x_search" => required(D::SearchSuccess, U::Request),
        "images" => required(
            D::Image {
                size: "1024x1024".into(),
            },
            U::Image,
        ),
        "cachedContents" => required(D::CacheStorage, U::TokenSecond),
        "tts" => required(D::Speech, U::Character),
        "stt" | "realtime" => required(D::Audio, U::Millisecond),
        "video" => required(D::Video, U::Millisecond),
        "embeddings" => required(D::Input, U::Token),
        _ => return vec![required(D::Input, U::Token), required(D::Output, U::Token)],
    }]
}
