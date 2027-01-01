// Keep the protocol and transport paired. Advertising one combined list
// would incorrectly promise Messages over WS and Live over HTTP.
#[derive(serde::Serialize)]
pub struct InputProfile {
    pub transports: &'static [&'static str],
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}

pub fn profiles(operation: &str) -> Option<&'static [InputProfile]> {
    const HTTP: &[&str] = &["json", "sse"];
    Some(match operation {
        "systemone" => &[InputProfile {
            transports: &["json"],
            required: &["model", "state", "questions"],
            optional: &[],
        }],
        "interactions" => &[InputProfile {
            transports: &["json"],
            required: &["model", "input"],
            optional: &["previous_interaction_id", "system_instruction"],
        }],
        "cachedContents" => &[InputProfile {
            transports: &["json"],
            required: &["model", "contents"],
            optional: &["ttl", "displayName", "systemInstruction"],
        }],
        "web_search" | "x_search" => &[InputProfile {
            transports: &["json"],
            required: &["model", "query"],
            optional: &["max_results"],
        }],
        "proxy_search" => &[InputProfile {
            transports: &["json"],
            required: &["model", "query", "connector"],
            optional: &["max_results"],
        }],
        "alpha_search" => &[InputProfile {
            transports: &["json"],
            required: &["model", "input"],
            optional: &["query"],
        }],
        "tts" => &[InputProfile {
            transports: &["json"],
            required: &["model", "text", "voice_id"],
            optional: &["language"],
        }],
        "stt" => &[InputProfile {
            transports: &["multipart"],
            required: &["model", "file"],
            optional: &["language"],
        }],
        "video" => &[InputProfile {
            transports: &["json"],
            required: &["model", "prompt", "duration"],
            optional: &[],
        }],
        "realtime" => &[InputProfile {
            transports: &["ws"],
            required: &["model"],
            optional: &[],
        }],
        "embeddings" => &[InputProfile {
            transports: &["json"],
            required: &["model", "input"],
            optional: &["encoding_format", "dimensions"],
        }],
        "generateContent" => &[InputProfile {
            transports: HTTP,
            required: &["contents"],
            optional: &["generationConfig.maxOutputTokens"],
        }],
        "chat" => &[InputProfile {
            transports: HTTP,
            required: &["model", "messages"],
            optional: &["stream", "max_tokens", "max_completion_tokens", "tools"],
        }],
        "responses" => &[
            InputProfile {
                transports: HTTP,
                required: &["model", "input"],
                optional: &[
                    "stream",
                    "instructions",
                    "max_output_tokens",
                    "tools",
                    "reasoning",
                    "previous_response_id",
                    "retain_history",
                ],
            },
            InputProfile {
                transports: &["ws"],
                required: &["type", "event_id", "response"],
                optional: &["response.tools"],
            },
        ],
        "messages" => &[InputProfile {
            transports: HTTP,
            required: &["model", "messages", "max_tokens"],
            optional: &[
                "stream",
                "system",
                "tools",
                "thinking",
                "previous_message_id",
                "retain_history",
                "cache_control",
            ],
        }],
        "live" => &[InputProfile {
            transports: &["ws"],
            required: &["setup.model", "requestId", "clientContent"],
            optional: &["setup.tools"],
        }],
        "images" => &[InputProfile {
            transports: &["json"],
            required: &["model", "prompt"],
            optional: &[],
        }],
        _ => return None,
    })
}
