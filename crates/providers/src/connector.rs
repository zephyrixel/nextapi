//! Authenticated inference uses the origin already bound to the OAuth grant.
//! Neither a public model name nor a downstream header can select a target.
use crate::{
    oauth::{Platform, Provider, Tokens},
    transport::{Decoder, Exchange},
};
use core_types::CallId;
use inference::chat::{Chat, Message};
use reqwest::{Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use wire::{
    chat::{Format, ResponseDecoder},
    messages,
    native::{self, Input},
    responses,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    #[serde(default)]
    pub pinned: bool,
    pub response_model: Option<String>,
    #[serde(default)]
    pub allow_ai_credits: bool,
    #[serde(default)]
    retired: bool,
    pub upstream: String,
    /// An explicit allowlist narrows the platform defaults, e.g. for a
    /// Responses-only deployment. Unknown or empty sets fail at startup.
    operations: Option<std::collections::BTreeSet<String>>,
    /// Hard upper bound on total billable tokens for this model, including
    /// input. The gateway reserves this ceiling before opening the exchange.
    pub context_tokens: u32,
}

impl Model {
    // A provider-specified catalog entry takes precedence over family defaults.
    pub(crate) fn opencode(&mut self, zen: bool) {
        let name = self.upstream.to_ascii_lowercase();
        let operation = if ["gpt-", "grok-", "muse-spark-"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
        {
            "responses"
        } else if name.starts_with(if zen { "claude-" } else { "minimax-" })
            || name.starts_with("qwen") && !(zen && name == "qwen3.8-max")
        {
            "messages"
        } else {
            "chat"
        };
        self.operations
            .get_or_insert_with(|| [operation.to_owned()].into());
    }

    pub(crate) fn valid(&self, alias: &str, platform: Platform) -> bool {
        (!self.allow_ai_credits || platform == Platform::Antigravity)
            && (self.response_model.is_none() || platform == Platform::Bedrock)
            && [alias, self.upstream.as_str()]
                .into_iter()
                .chain(self.response_model.as_deref())
                .all(|name| {
                    (1..=128).contains(&name.len())
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
                })
            && (1..=i32::MAX as u32).contains(&self.context_tokens)
            && (platform != Platform::OpencodeGo
                || self.operations.as_ref().is_some_and(|ops| ops.len() == 1))
            && self.operations.as_ref().is_none_or(|ops| {
                !ops.is_empty()
                    && ops
                        .iter()
                        .all(|op| Protocol::resolve(platform, op).is_some())
            })
    }
}

#[derive(Clone, Copy)]
pub enum Protocol {
    Media,
    Images,
    Action,
    CompatibleChat,
    Chat,
    Responses,
    Messages,
    GeminiChat,
    Embeddings,
    Generate,
}

impl Protocol {
    pub(crate) fn resolve(platform: Platform, operation: &str) -> Option<Self> {
        match (platform, operation) {
            (
                Platform::Kimi
                | Platform::Zhipu
                | Platform::Deepseek
                | Platform::Minimax
                | Platform::OpencodeGo
                | Platform::OllamaCloud
                | Platform::Grok,
                "chat",
            ) => Some(Self::CompatibleChat),
            (
                Platform::Kimi
                | Platform::Deepseek
                | Platform::Minimax
                | Platform::OpencodeGo
                | Platform::OllamaCloud
                | Platform::Grok,
                "responses",
            ) => Some(Self::Responses),
            (
                Platform::Kimi
                | Platform::Zhipu
                | Platform::Deepseek
                | Platform::Minimax
                | Platform::OpencodeGo
                | Platform::OllamaCloud
                | Platform::Bedrock
                | Platform::Antigravity,
                "messages",
            ) => Some(Self::Messages),
            (Platform::Antigravity, "generateContent") => Some(Self::Generate),
            (_, "proxy_search") if platform.upstream().is_some() => Some(Self::Action),
            (Platform::Gemini, "interactions" | "cachedContents")
            | (Platform::Openai, "alpha_search" | "web_search")
            | (Platform::Grok, "web_search" | "x_search") => Some(Self::Action),
            (Platform::Grok, "stt" | "tts" | "video" | "realtime") => Some(Self::Action),
            (Platform::Openai | Platform::Grok, "images") => Some(Self::Images),
            (
                Platform::Openai,
                "videos" | "seedance" | "tts" | "stt" | "voices" | "realtime" | "video_read",
            ) => Some(Self::Media),
            (Platform::Gemini, "gemini_batch" | "vertex_batch") => Some(Self::Media),
            (Platform::Openai, "embeddings") => Some(Self::Embeddings),
            (Platform::Gemini, "generateContent") => Some(Self::Generate),
            (Platform::Openai, "chat") => Some(Self::Chat),
            (Platform::Openai, "responses") => Some(Self::Responses),
            (Platform::Claude, "messages") => Some(Self::Messages),
            (Platform::Gemini, "chat" | "responses") => Some(Self::GeminiChat),
            _ => None,
        }
    }

    pub fn prepare(
        self,
        model: &Model,
        input: &Input,
        platform: &str,
        display_upstream: bool,
    ) -> Option<Request> {
        if let Input::Conversation(chat, _) = input {
            if platform == "ollama_cloud"
                && (chat.native.previous.is_some()
                    || chat.native.retain
                    || chat.native.compact
                    || !chat.native.prefix.is_empty())
            {
                return None;
            }
            if chat.messages.iter().any(|m| matches!(m, Message::Assistant { reasoning_content:Some(t), .. }
                if platform!="deepseek" || !matches!(self,Self::CompatibleChat) || t.is_empty() || t.len()>65536)) {
                return None;
            }
            if !matches!(platform, "openai" | "claude")
                && (chat.service_tier.is_some() || chat.native.compact)
            {
                return None;
            }
        }
        let body = match (self, input) {
            (Self::Action, Input::Action(a)) => {
                serde_json::to_vec(&a.request(&model.upstream)?).ok()?
            }
            (Self::Embeddings, Input::Embeddings(e)) => {
                let mut request =
                    json!({"model":model.upstream,"input":e.texts(),"encoding_format":"float"});
                if let Some(n) = e.dimensions {
                    request["dimensions"] = n.into();
                }
                serde_json::to_vec(&request).ok()?
            }
            (Self::Generate, Input::Generate { body, .. })
                if body.max_output().is_none_or(|n| n <= model.context_tokens) =>
            {
                serde_json::to_vec(body).ok()?
            }
            (_, Input::Conversation(chat, format)) => self.conversation(model, chat, *format)?,
            _ => return None,
        };
        Some(Request {
            protocol: self,
            display_upstream,
            allow_ai_credits: model.allow_ai_credits,
            response_model: model.response_model.clone(),
            body: body.into(),
            upstream: model.upstream.clone(),
        })
    }

    fn conversation(self, model: &Model, input: &Chat, format: Format) -> Option<Vec<u8>> {
        if input.max_tokens.is_some_and(|n| n > model.context_tokens) {
            return None;
        }
        let body = match self {
            Self::Responses if format == Format::Responses => {
                responses::request(input, &model.upstream).ok()?
            }
            Self::Messages if format == Format::Messages && input.service_tier.is_none() => {
                messages::request_for(input, &model.upstream).ok()?
            }
            Self::CompatibleChat | Self::Chat | Self::GeminiChat
                if format == Format::Chat
                    || (matches!(self, Self::GeminiChat) && format == Format::Responses) =>
            {
                if matches!(self, Self::GeminiChat)
                    && (input.service_tier.is_some()
                        || input.native.reasoning.is_some()
                        || input.native.previous.is_some()
                        || input.native.retain)
                {
                    return None;
                }
                if input.messages.iter().any(|m| {
                    matches!(m, Message::Assistant{text_blocks,..}
                    if text_blocks.iter().any(|b| b.after_calls != 0))
                }) {
                    return None;
                }
                let mut request = json!({
                    "model":model.upstream, "messages":input.messages,"stream":input.stream
                });
                if let Some(tier) = input.service_tier {
                    request["service_tier"] = json!(tier);
                }
                if !input.tools.is_empty() {
                    request["tools"] = json!(input.tools);
                }
                if let Some(limit) = input.max_tokens {
                    let field = if matches!(self, Self::Chat) {
                        "max_completion_tokens"
                    } else {
                        "max_tokens"
                    };
                    request[field] = Value::from(limit);
                }
                if input.stream {
                    request["stream_options"] = json!({"include_usage":true});
                }
                serde_json::to_vec(&request).ok()?
            }
            _ => return None,
        };
        Some(body)
    }
}

impl Request {
    pub fn upstream(&self) -> &str {
        &self.upstream
    }
    pub fn history(&self) -> Option<Vec<Value>> {
        let key = match self.protocol {
            Protocol::Messages => "messages",
            Protocol::Responses => "input",
            _ => return None,
        };
        let mut body: Value = serde_json::from_slice(&self.body).ok()?;
        serde_json::from_value(body.get_mut(key)?.take()).ok()
    }
}
pub struct Request {
    protocol: Protocol,
    display_upstream: bool,
    pub allow_ai_credits: bool,
    response_model: Option<String>,
    pub(crate) body: bytes::Bytes,
    upstream: String,
}

#[derive(Debug)]
pub enum Failure {
    Content,
    JobFailed,
    NotSent,
    Rejected,
    Forbidden,
    RateLimited(Option<u32>),
    Timeout,
    Unavailable(Option<u32>),
    Invalid,
}

pub(crate) fn status(response: &Response) -> Result<(), Failure> {
    match response.status() {
        StatusCode::OK => Ok(()),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => {
            let seconds = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| {
                    v.parse::<u32>().ok().or_else(|| {
                        let when = chrono::DateTime::parse_from_rfc2822(v).ok()?;
                        u32::try_from((when.timestamp() - chrono::Utc::now().timestamp()).max(0))
                            .ok()
                    })
                })
                .filter(|n| *n <= 86400);
            if response.status() == StatusCode::SERVICE_UNAVAILABLE {
                Err(Failure::Unavailable(seconds))
            } else {
                Err(Failure::RateLimited(seconds))
            }
        }
        StatusCode::UNAUTHORIZED => Err(Failure::Rejected),
        StatusCode::FORBIDDEN => Err(Failure::Forbidden),
        StatusCode::GATEWAY_TIMEOUT | StatusCode::REQUEST_TIMEOUT => Err(Failure::Timeout),
        _ => Err(Failure::Invalid),
    }
}

impl Provider {
    pub fn models(&self) -> &std::collections::BTreeMap<String, Model> {
        &self.config.models
    }

    pub fn route(&self, alias: &str, operation: &str) -> Option<(Protocol, &Model)> {
        let model = self.models().get(alias)?;
        if self.config.platform == Platform::Antigravity
            && model.operations.is_none()
            && ((operation == "messages" && !model.upstream.starts_with("claude"))
                || (operation == "generateContent" && !model.upstream.starts_with("gemini")))
        {
            return None;
        }
        if operation == "proxy_search" && self.config.search.is_none() {
            return None;
        }
        if model.retired
            || model.operations.as_ref().map_or(
                !matches!(operation, "chat" | "responses" | "messages")
                    && !(self.config.platform == Platform::Antigravity
                        && operation == "generateContent"),
                |ops| !ops.contains(operation),
            )
        {
            return None;
        }
        Some((Protocol::resolve(self.config.platform, operation)?, model))
    }

    pub async fn count_tokens(
        &self,
        tokens: &Tokens,
        model: &Model,
        input: &Chat,
    ) -> Result<u32, crate::oauth::Error> {
        use crate::oauth::{Error, read};
        let (path, data) = match self.config.platform {
            Platform::Antigravity => {
                let body =
                    messages::count_request(input, &model.upstream).map_err(|_| Error::Invalid)?;
                let body = crate::antigravity::from_messages(&body).ok_or(Error::Invalid)?;
                return self.count_internal(tokens, model, body).await;
            }
            Platform::Claude => (
                "/v1/messages/count_tokens",
                messages::count_request(input, &model.upstream),
            ),
            Platform::Openai => (
                "/v1/responses/input_tokens",
                responses::count_request(input, &model.upstream),
            ),
            _ => return Err(Error::Denied),
        };
        let endpoint = self.api.join(path).map_err(|_| Error::Invalid)?;
        let data = data.map_err(|_| Error::Invalid)?;
        let request = self
            .authorized(self.client.post(endpoint), tokens)
            .json(&data);
        let response = read(request).await?;
        if self.config.platform == Platform::Openai && response["object"] != "response.input_tokens"
        {
            return Err(Error::Invalid);
        }
        response
            .get("input_tokens")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Error::Invalid)
    }

    pub async fn count_gemini(
        &self,
        tokens: &Tokens,
        model: &Model,
        input: &native::Generate,
    ) -> Result<u32, crate::oauth::Error> {
        use crate::oauth::{Error, read};
        if self.config.platform == Platform::Antigravity && input.max_output().is_none() {
            return self
                .count_internal(
                    tokens,
                    model,
                    serde_json::to_value(input).map_err(|_| Error::Invalid)?,
                )
                .await;
        }
        if self.config.platform != Platform::Gemini || input.max_output().is_some() {
            return Err(Error::Invalid);
        }
        let url = self
            .api
            .join(&format!("/v1beta/models/{}:countTokens", model.upstream))
            .map_err(|_| Error::Invalid)?;
        read(self.authorized(self.client.post(url), tokens).json(input))
            .await?
            .get("totalTokens")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Error::Invalid)
    }

    pub async fn infer(
        &self,
        tokens: &Tokens,
        request: &Request,
        call: CallId,
        input: &Input,
    ) -> Result<Exchange, Failure> {
        if let Input::Action(a) = input {
            return self.action(tokens, request, a).await;
        }
        let gemini;
        let path = match request.protocol {
            Protocol::Images | Protocol::Action | Protocol::Media => return Err(Failure::NotSent),
            Protocol::Embeddings => "/v1/embeddings",
            Protocol::Generate => {
                let action = if input.stream() {
                    "streamGenerateContent?alt=sse"
                } else {
                    "generateContent"
                };
                gemini = format!("/v1beta/models/{}:{action}", request.upstream);
                &gemini
            }
            Protocol::Responses if input.compact() => "/v1/responses/compact",
            Protocol::Responses => &self.config.path("responses"),
            Protocol::CompatibleChat => &self.config.path("chat/completions"),
            Protocol::Chat => "/v1/chat/completions",
            Protocol::Messages => &self.config.path("messages"),
            Protocol::GeminiChat => "/v1beta/openai/chat/completions",
        };
        let stream = input.stream();
        let mut wrapper = None;
        let (builder, body) = match self.config.platform {
            Platform::Bedrock => {
                let (builder, body) =
                    self.bedrock(tokens, &request.upstream, &request.body, stream)?;
                if stream {
                    wrapper = Some(crate::transport::Wrapper::Bedrock(Default::default()))
                }
                (builder, body)
            }
            Platform::Antigravity => {
                let claude = matches!(request.protocol, Protocol::Messages);
                let (builder, body) = self.internal(tokens, request, call, stream, claude)?;
                wrapper = Some(crate::transport::Wrapper::Internal(Box::new(
                    crate::antigravity::Reply::new(claude, call, &request.upstream),
                )));
                (builder, body)
            }
            _ => {
                let endpoint = self.api.join(path).map_err(|_| Failure::NotSent)?;
                let mut builder = self.authorized(self.client.post(endpoint), tokens);
                if matches!(request.protocol, Protocol::Messages)
                    && self.config.platform != Platform::Claude
                {
                    builder = builder.header("anthropic-version", "2023-06-01");
                }
                (builder, request.body.clone())
            }
        };
        let response = builder
            .header("content-type", "application/json")
            .header(
                "accept",
                if stream && self.config.platform == Platform::Bedrock {
                    "application/vnd.amazon.eventstream"
                } else if input.stream() {
                    "text/event-stream"
                } else {
                    "application/json"
                },
            )
            .timeout(Duration::from_secs(120))
            .body(body)
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() || e.is_builder() {
                    Failure::NotSent
                } else if e.is_timeout() {
                    Failure::Timeout
                } else {
                    Failure::Invalid
                }
            })?;
        if response.status() == StatusCode::TOO_MANY_REQUESTS
            && self.config.platform == Platform::Zhipu
            && self.config.mode == Some(crate::profile::Mode::Coding)
        {
            let fallback = status(&response);
            if let Some(reset) = crate::profile::reset_seconds(response).await {
                return Err(Failure::RateLimited(Some(reset)));
            }
            return Err(fallback.err().unwrap_or(Failure::Invalid));
        }
        if matches!(response.status().as_u16(), 400 | 403 | 422) {
            let fallback = status(&response);
            let mut body = Vec::new();
            let mut reply = response;
            while let Ok(Some(chunk)) = reply.chunk().await {
                if body.len() + chunk.len() > 65536 {
                    break;
                }
                body.extend_from_slice(&chunk);
            }
            return Err(if crate::safeguard::rejected(&body) {
                Failure::Content
            } else {
                fallback.err().unwrap_or(Failure::Invalid)
            });
        }
        status(&response)?;
        let decoder = match (request.protocol, input) {
            (Protocol::Embeddings, Input::Embeddings(e)) => {
                Decoder::Embeddings(native::embeddings::Parser::new(&request.upstream, e))
            }
            (Protocol::Generate, Input::Generate { .. }) => {
                Decoder::Generate(native::generate::Parser::new(&request.upstream))
            }
            (Protocol::Responses, _) => Decoder::Responses(
                responses::Parser::new(call.get(), input.tools())
                    .upstream(&request.upstream)
                    .compact(input.compact()),
            ),
            (Protocol::Messages, _) => Decoder::Messages(
                messages::Parser::new(call.get(), input.tools()).upstream(
                    request
                        .response_model
                        .as_deref()
                        .unwrap_or(&request.upstream),
                ),
            ),
            (
                Protocol::CompatibleChat | Protocol::Chat | Protocol::GeminiChat,
                Input::Conversation(_, format),
            ) => Decoder::Chat(
                ResponseDecoder::new(*format, call.get(), input.tools())
                    .upstream(&request.upstream),
            ),
            _ => return Err(Failure::Invalid),
        };
        Exchange::wrapped(
            response,
            decoder,
            stream,
            wrapper,
            request.display_upstream.then(|| request.upstream.clone()),
        )
        .map_err(|_| Failure::Invalid)
    }
}
