//! Authenticated inference uses the origin already bound to the OAuth grant.
//! Neither a public model name nor a downstream header can select a target.
use crate::{
    adaptation::{
        self, AdaptationError, AttemptFacts, ClientAdaptation, Intent, Purpose, RequestFacts,
    },
    oauth::{Platform, Provider, Tokens},
    transport::{Decoder, Exchange},
};
use core_types::CallId;
use inference::chat::{
    Chat, Message, ServiceTier,
    native::{Effort, Thinking},
};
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
    pub(crate) adaptation: Option<adaptation::Restriction>,
    #[serde(skip)]
    pub(crate) policy: std::sync::Arc<adaptation::EffectivePolicy>,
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
    pub(crate) operations: Option<std::collections::BTreeSet<String>>,
    /// Hard upper bound on total billable tokens for this model, including
    /// input. The gateway reserves this ceiling before opening the exchange.
    pub context_tokens: u32,
    service_tiers: Option<Vec<ServiceTier>>,
    max_reasoning_effort: Option<Effort>,
    max_thinking_tokens: Option<u32>,
}

impl Model {
    pub(crate) fn supports(&self, platform: Platform, operation: &str) -> bool {
        Protocol::resolve(platform, operation).is_some()
            && self.operations.as_ref().map_or(
                matches!(operation, "chat" | "responses" | "messages")
                    || platform == Platform::Typesafe && operation == "systemone"
                    || platform == Platform::Antigravity && operation == "generateContent",
                |ops| ops.contains(operation),
            )
    }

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

    fn admits(&self, input: &Input) -> bool {
        let Input::Conversation(chat, _) = input else {
            return true;
        };
        self.service_tiers
            .as_ref()
            .is_none_or(|tiers| tiers.contains(&chat.service_tier.unwrap_or(ServiceTier::Default)))
            && self.max_reasoning_effort.is_none_or(|limit| {
                chat.native
                    .reasoning
                    .as_ref()
                    .is_none_or(|r| r.effort <= limit)
            })
            && self.max_thinking_tokens.is_none_or(|limit| {
                !matches!(chat.native.thinking,
                Some(Thinking::Enabled {budget_tokens}) if budget_tokens>limit)
            })
    }

    pub(crate) fn valid(&self, alias: &str, platform: Platform) -> bool {
        self.service_tiers.as_ref().is_none_or(|tiers| {
            !tiers.is_empty()
                && tiers.len() <= 3
                && tiers
                    .iter()
                    .enumerate()
                    .all(|(i, t)| !tiers[..i].contains(t))
        }) && self
            .max_thinking_tokens
            .is_none_or(|max| max <= self.context_tokens)
            && (!self.allow_ai_credits || platform == Platform::Antigravity)
            && (self.response_model.is_none() || platform == Platform::Bedrock)
            && [
                alias,
                if platform == Platform::Cline {
                    self.upstream
                        .strip_prefix("cline-pass/")
                        .unwrap_or(&self.upstream)
                } else {
                    &self.upstream
                },
            ]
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
            (Platform::Typesafe | Platform::OllamaCloud, "systemone") => Some(Self::Action),
            (Platform::Typesafe, _) => None,
            (Platform::CommandCode | Platform::Cline, "chat") => Some(Self::CompatibleChat),
            (Platform::CommandCode, "messages") => Some(Self::Messages),
            (Platform::CommandCode, "responses") => Some(Self::Responses),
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
        intent: &Intent,
        purpose: Purpose,
    ) -> Result<Request, AdaptationError> {
        if !model.admits(input) {
            return Err(AdaptationError::Capability);
        }
        let plan = self.plan(
            RequestFacts {
                input,
                intent,
                purpose,
            },
            &model.policy,
        )?;
        let body = self
            .encode(model, input, platform, purpose)
            .ok_or(AdaptationError::Capability)?;
        let body = plan.encode(self, body)?;
        Ok(Request {
            protocol: self,
            compact: input.compact(),
            display_upstream,
            allow_ai_credits: model.allow_ai_credits,
            response_model: model.response_model.clone(),
            body,
            upstream: model.upstream.clone(),
            plan: Box::new(plan),
        })
    }

    fn encode(
        self,
        model: &Model,
        input: &Input,
        platform: &str,
        purpose: Purpose,
    ) -> Option<Vec<u8>> {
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
                if purpose == Purpose::Count && platform == "gemini" {
                    body.count_request(&model.upstream)?
                } else {
                    serde_json::to_vec(body).ok()?
                }
            }
            (Self::Messages, Input::Conversation(chat, Format::Messages))
                if purpose == Purpose::Count =>
            {
                serde_json::to_vec(&messages::count_request(chat, &model.upstream).ok()?).ok()?
            }
            (Self::Responses, Input::Conversation(chat, Format::Responses))
                if purpose == Purpose::Count =>
            {
                serde_json::to_vec(&responses::count_request(chat, &model.upstream).ok()?).ok()?
            }
            (_, Input::Conversation(chat, format)) => self.conversation(model, chat, *format)?,
            _ => return None,
        };
        Some(body)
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
    pub fn estimated_input_tokens(&self) -> Option<u32> {
        u32::try_from(self.body.len().div_ceil(3)).ok()
    }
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
    compact: bool,
    plan: Box<adaptation::AdaptationPlan>,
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

/// Contains all per-attempt state and can only be consumed once.
pub struct BoundRequest<'a> {
    request: &'a Request,
    call: CallId,
    builder: Option<reqwest::RequestBuilder>,
    wrapper: Option<crate::transport::Wrapper>,
    names: wire::adaptation::ToolNames,
}

impl Provider {
    // Cline uses one authorization and two wallets. Never let an alias of the
    // same wallet bypass a provider cooldown, or pause the other wallet.
    pub fn limited_models(&self, alias: &str) -> Vec<String> {
        if self.config.platform == Platform::Cline
            && let Some(model) = self.models().get(alias)
        {
            let pass = model.upstream.starts_with("cline-pass/");
            return self
                .models()
                .iter()
                .filter(|(_, m)| m.upstream.starts_with("cline-pass/") == pass)
                .map(|(name, _)| name.clone())
                .collect();
        }
        vec![alias.to_owned()]
    }

    pub fn models(&self) -> &std::collections::BTreeMap<String, Model> {
        &self.config.models
    }

    pub fn route(&self, alias: &str, operation: &str) -> Option<(Protocol, &Model)> {
        let model = self.models().get(alias)?;
        Some((self.model_protocol(model, operation)?, model))
    }

    pub(crate) fn model_protocol(&self, model: &Model, operation: &str) -> Option<Protocol> {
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
        if model.retired || !model.supports(self.config.platform, operation) {
            return None;
        }
        Protocol::resolve(self.config.platform, operation)
    }

    pub async fn count_tokens(
        &self,
        tokens: &Tokens,
        request: &Request,
        facts: &AttemptFacts,
        model: &Model,
    ) -> Result<u32, crate::oauth::Error> {
        use crate::oauth::{Error, read};
        if request.plan.purpose != Purpose::Count {
            return Err(Error::Invalid);
        }
        if self.config.platform == Platform::Antigravity {
            let mut data = serde_json::from_slice(&request.body).map_err(|_| Error::Invalid)?;
            if matches!(request.protocol, Protocol::Messages) {
                data = crate::antigravity::from_messages(&data).ok_or(Error::Invalid)?;
            }
            return self.count_internal(tokens, model, data).await;
        }
        let bound = self
            .bind(tokens, request, facts)
            .map_err(|_| Error::Invalid)?;
        let response = read(bound.builder.ok_or(Error::Invalid)?).await?;
        if self.config.platform == Platform::Openai && response["object"] != "response.input_tokens"
        {
            return Err(Error::Invalid);
        }
        let field = if self.config.platform == Platform::Gemini {
            "totalTokens"
        } else {
            "input_tokens"
        };
        response
            .get(field)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Error::Invalid)
    }

    /// Assemble the entire request before the supervisor marks it sent.
    pub fn bind<'a>(
        &self,
        tokens: &Tokens,
        request: &'a Request,
        facts: &AttemptFacts,
    ) -> Result<BoundRequest<'a>, Failure> {
        let call = facts.call;
        let stream = request.plan.stream;
        let count = request.plan.purpose == Purpose::Count;
        let mut bound = BoundRequest {
            request,
            call,
            builder: None,
            wrapper: None,
            names: Default::default(),
        };
        if matches!(request.protocol, Protocol::Action) {
            return Ok(bound);
        }
        let (builder, body) = match self.config.platform {
            Platform::Bedrock => {
                if stream {
                    bound.wrapper = Some(crate::transport::Wrapper::Bedrock(Default::default()));
                }
                self.bedrock(tokens, &request.upstream, &request.body, stream)?
            }
            Platform::Antigravity => {
                let claude = matches!(request.protocol, Protocol::Messages);
                bound.wrapper = Some(crate::transport::Wrapper::Internal(Box::new(
                    crate::antigravity::Reply::new(claude, call, &request.upstream),
                )));
                self.internal(tokens, request, call, stream, claude)?
            }
            _ => {
                let path = match request.protocol {
                    Protocol::Images | Protocol::Action | Protocol::Media => {
                        return Err(Failure::NotSent);
                    }
                    Protocol::Embeddings => "/v1/embeddings".into(),
                    Protocol::Generate => {
                        let action = if count {
                            "countTokens"
                        } else if stream {
                            "streamGenerateContent?alt=sse"
                        } else {
                            "generateContent"
                        };
                        format!("/v1beta/models/{}:{action}", request.upstream)
                    }
                    Protocol::Responses if count => "/v1/responses/input_tokens".into(),
                    Protocol::Messages if count => "/v1/messages/count_tokens".into(),
                    Protocol::Responses if request.compact => "/v1/responses/compact".into(),
                    Protocol::Responses => self.config.path("responses"),
                    Protocol::CompatibleChat => self.config.path("chat/completions"),
                    Protocol::Chat => "/v1/chat/completions".into(),
                    Protocol::Messages => self.config.path("messages"),
                    Protocol::GeminiChat => "/v1beta/openai/chat/completions".into(),
                };
                let endpoint = self.api.join(&path).map_err(|_| Failure::NotSent)?;
                let profile = request
                    .protocol
                    .bind(&request.plan, facts, &request.body)
                    .map_err(|_| Failure::NotSent)?;
                let client = if request.plan.active {
                    &self.inference
                } else {
                    &self.client
                };
                let mut builder = self.authorized(client.post(endpoint), tokens);
                if matches!(request.protocol, Protocol::Messages)
                    && self.config.platform != Platform::Claude
                {
                    builder = builder.header("anthropic-version", adaptation::MESSAGES_VERSION);
                }
                bound.names = profile.names;
                (builder.headers(profile.headers), profile.body)
            }
        };
        let mut builder = builder
            .header("content-type", "application/json")
            .body(body);
        if !count {
            let accept = if stream && self.config.platform == Platform::Bedrock {
                "application/vnd.amazon.eventstream"
            } else if stream {
                "text/event-stream"
            } else {
                "application/json"
            };
            builder = builder
                .header("accept", accept)
                .timeout(Duration::from_secs(120));
        }
        let (client, built) = builder.build_split();
        let mut built = built.map_err(|_| Failure::NotSent)?;
        if request.plan.active
            && let Some(signer) = self
                .config
                .adaptation
                .as_ref()
                .and_then(|a| a.signing.as_ref())
        {
            built
                .headers_mut()
                .entry("user-agent")
                .or_insert(reqwest::header::HeaderValue::from_static("NextAPI"));
            signer
                .sign(&mut built, facts)
                .map_err(|_| Failure::NotSent)?;
        }
        bound.builder = Some(reqwest::RequestBuilder::from_parts(client, built));
        Ok(bound)
    }

    pub async fn infer(
        &self,
        tokens: &Tokens,
        bound: BoundRequest<'_>,
        input: &Input,
    ) -> Result<Exchange, Failure> {
        let BoundRequest {
            request,
            call,
            builder,
            wrapper,
            names,
        } = bound;
        if let Input::Action(a) = input {
            return self.action(tokens, request, a).await;
        }
        let stream = request.plan.stream;
        let response = builder.ok_or(Failure::NotSent)?.send().await.map_err(|e| {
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
                    .tool_names(names)
                    .upstream(&request.upstream)
                    .compact(input.compact()),
            ),
            (Protocol::Messages, _) => Decoder::Messages(
                messages::Parser::new(call.get(), input.tools())
                    .tool_names(names)
                    .upstream(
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
                    .tool_names(names)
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

impl Failure {
    pub fn evidence(&self) -> inference::failure::Evidence {
        use inference::failure::Evidence;
        match *self {
            Self::Content => Evidence::ContentRefused,
            Self::NotSent => Evidence::NotSent,
            Self::Forbidden => Evidence::ModelPermission,
            Self::Rejected => Evidence::AuthorizationRejected,
            Self::RateLimited(seconds) => Evidence::RateLimited(seconds),
            Self::Timeout => Evidence::Timeout,
            Self::Unavailable(seconds) => Evidence::Unavailable(seconds),
            Self::Invalid => Evidence::Invalid,
        }
    }
}

pub fn supports_count(protocol: Protocol, platform: &str, local: bool) -> bool {
    matches!(
        protocol,
        Protocol::Messages | Protocol::Responses | Protocol::Generate
    ) && (local || matches!(platform, "claude" | "openai" | "gemini" | "antigravity"))
}
