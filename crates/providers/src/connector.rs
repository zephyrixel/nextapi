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
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub upstream: String,
    /// Hard upper bound on total billable tokens for this model, including
    /// input. The gateway reserves this ceiling before opening the exchange.
    pub context_tokens: u32,
}

impl Model {
    pub(crate) fn valid(&self, alias: &str) -> bool {
        [alias, self.upstream.as_str()].into_iter().all(|name| {
            (1..=128).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
        }) && (1..=i32::MAX as u32).contains(&self.context_tokens)
    }
}

#[derive(Clone, Copy)]
pub enum Protocol {
    Chat,
    Messages,
    GeminiChat,
}

impl Protocol {
    pub fn supports(self, operation: &str) -> bool {
        match self {
            Self::Messages => operation == "messages",
            Self::Chat | Self::GeminiChat => matches!(operation, "chat" | "responses"),
        }
    }

    pub fn prepare(self, model: &Model, input: &Chat, format: Format) -> Option<Request> {
        if input.max_tokens.is_some_and(|n| n > model.context_tokens) {
            return None;
        }
        let body = match self {
            Self::Messages if format == Format::Messages && input.service_tier.is_none() => {
                messages::request_for(input, &model.upstream).ok()?
            }
            Self::Chat | Self::GeminiChat if matches!(format, Format::Chat | Format::Responses) => {
                if matches!(self, Self::GeminiChat) && input.service_tier.is_some() {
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
        Some(Request {
            body,
            upstream: model.upstream.clone(),
            format,
        })
    }
}

pub struct Request {
    body: Vec<u8>,
    upstream: String,
    format: Format,
}

#[derive(Debug)]
pub enum Failure {
    NotSent,
    Rejected,
    RateLimited(Option<u32>),
    Timeout,
    Unavailable,
    Invalid,
}

fn status(response: &Response) -> Result<(), Failure> {
    match response.status() {
        StatusCode::OK => Ok(()),
        StatusCode::TOO_MANY_REQUESTS => {
            let seconds = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|n| *n <= 86400);
            Err(Failure::RateLimited(seconds))
        }
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Failure::Rejected),
        StatusCode::GATEWAY_TIMEOUT | StatusCode::REQUEST_TIMEOUT => Err(Failure::Timeout),
        StatusCode::SERVICE_UNAVAILABLE => Err(Failure::Unavailable),
        _ => Err(Failure::Invalid),
    }
}

impl Provider {
    pub fn models(&self) -> &std::collections::BTreeMap<String, Model> {
        &self.config.models
    }

    pub fn protocol(&self) -> Option<Protocol> {
        match self.config.platform {
            Platform::Openai => Some(Protocol::Chat),
            Platform::Claude => Some(Protocol::Messages),
            Platform::Gemini => Some(Protocol::GeminiChat),
            _ => None,
        }
    }

    pub async fn count_tokens(
        &self,
        tokens: &Tokens,
        model: &Model,
        input: &Chat,
    ) -> Result<u32, crate::oauth::Error> {
        use crate::oauth::{Error, read};
        if self.config.platform != Platform::Claude {
            return Err(Error::Denied);
        }
        let endpoint = self
            .resource
            .join("/v1/messages/count_tokens")
            .map_err(|_| Error::Invalid)?;
        let data = messages::count_request(input, &model.upstream).map_err(|_| Error::Invalid)?;
        let request = self
            .headers(self.client.post(endpoint))
            .bearer_auth(&tokens.access_token)
            .json(&data);
        let response = read(request).await?;
        response
            .get("input_tokens")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Error::Invalid)
    }

    pub async fn infer(
        &self,
        tokens: &Tokens,
        request: &Request,
        call: CallId,
        input: &Chat,
    ) -> Result<Exchange, Failure> {
        let protocol = self.protocol().ok_or(Failure::NotSent)?;
        let path = match protocol {
            Protocol::Chat => "/v1/chat/completions",
            Protocol::Messages => "/v1/messages",
            Protocol::GeminiChat => "/v1beta/openai/chat/completions",
        };
        let endpoint = self.resource.join(path).map_err(|_| Failure::NotSent)?;
        let response = self
            .headers(self.client.post(endpoint))
            .bearer_auth(&tokens.access_token)
            .header("content-type", "application/json")
            .header(
                "accept",
                if input.stream {
                    "text/event-stream"
                } else {
                    "application/json"
                },
            )
            .timeout(Duration::from_secs(120))
            .body(request.body.clone())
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
        status(&response)?;
        let decoder = match protocol {
            Protocol::Messages => Decoder::Messages(
                messages::Parser::new(call.get(), &input.tools).upstream(&request.upstream),
            ),
            _ => Decoder::Chat(
                ResponseDecoder::new(request.format, call.get(), &input.tools)
                    .upstream(&request.upstream),
            ),
        };
        Exchange::start(response, decoder, input.stream).map_err(|_| Failure::Invalid)
    }
}
