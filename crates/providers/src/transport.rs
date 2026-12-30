#[cfg(feature = "fixtures")]
use core_types::{AccountId, CallId};
use inference::chat::Proof;
use std::collections::VecDeque;
use wire::native::{self, Input};
use wire::{
    chat::{Part, ResponseDecoder},
    messages, responses,
};

#[cfg(feature = "fixtures")]
#[path = "simulated.rs"]
pub mod simulated;

pub(crate) enum Decoder {
    Embeddings(native::embeddings::Parser),
    Generate(native::generate::Parser),
    Chat(ResponseDecoder),
    Responses(responses::Parser),
    Messages(messages::Parser),
}

pub struct Exchange {
    guard:crate::safeguard::Guardrail,
    refused:bool,
    response: reqwest::Response,
    #[cfg(feature = "fixtures")]
    pull: Option<(AccountId, CallId)>,
    decoder: Option<Decoder>,
    pending: VecDeque<Part>,
}

fn check_response(response: &reqwest::Response, stream: bool) -> Result<(), Proof> {
    let media = if stream {
        "text/event-stream"
    } else {
        "application/json"
    };
    if response.status() != 200
        || response.headers().get_all("content-type").iter().count() != 1
        || response.headers().contains_key("content-encoding")
        || response
            .content_length()
            .is_some_and(|n| n > wire::chat::LIMITS.total_bytes as u64)
        || response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .is_none_or(|s| !s.trim().eq_ignore_ascii_case(media))
    {
        return Err(Proof::Unknown);
    }
    Ok(())
}

impl Exchange {
    pub fn refused(&self)->bool{self.refused}
    pub async fn next(&mut self, input: &Input) -> Result<Part, Proof> {
        loop {
            if let Some(part) = self.pending.pop_front() {
                return Ok(part);
            }
            match self.response.chunk().await.map_err(|_| Proof::Unknown)? {
                Some(chunk) => {
                    if self.guard.push(&chunk){self.refused=true;return Err(Proof::Rejected)}
                    let parts = match self.decoder.as_mut().ok_or(Proof::Unknown)? {
                        Decoder::Embeddings(decoder) => decoder.push(&chunk),
                        Decoder::Generate(decoder) => {
                            decoder.push(&chunk, input.model(), input.stream())
                        }
                        Decoder::Chat(decoder) => {
                            decoder.push(&chunk, input.model(), input.stream())
                        }
                        Decoder::Responses(decoder) => {
                            decoder.push(&chunk, input.model(), input.stream())
                        }
                        Decoder::Messages(decoder) => {
                            decoder.push(&chunk, input.model(), input.stream())
                        }
                    };
                    self.pending.extend(parts.map_err(|_| Proof::Unknown)?);
                }
                None => {
                    if self.guard.finish(){self.refused=true;return Err(Proof::Rejected)}
                    #[cfg(feature = "fixtures")]
                    if let Some(value) = self.response.headers().get("x-simulation-next-bound") {
                        let Some(Decoder::Chat(decoder)) = &mut self.decoder else {
                            return Err(Proof::Unknown);
                        };
                        if self.pull.is_none() {
                            return Err(Proof::Unknown);
                        }
                        let next = value
                            .to_str()
                            .ok()
                            .and_then(|s| s.parse().ok())
                            .ok_or(Proof::Unknown)?;
                        let Input::Conversation(input, _) = input else {
                            return Err(Proof::Unknown);
                        };
                        return decoder
                            .checkpoint(next, input.max_tokens.unwrap_or(30))
                            .map_err(|_| Proof::Unknown);
                    }
                    return match self.decoder.take().ok_or(Proof::Unknown)? {
                        Decoder::Embeddings(decoder) => decoder.finish(input.model()),
                        Decoder::Generate(decoder) => decoder.finish(input.model(), input.stream()),
                        Decoder::Chat(decoder) => decoder.finish(input.model(), input.stream()),
                        Decoder::Responses(decoder) => {
                            decoder.finish(input.model(), input.stream())
                        }
                        Decoder::Messages(decoder) => decoder.finish(input.model(), input.stream()),
                    }
                    .map_err(|_| Proof::Unknown);
                }
            }
        }
    }
}

impl Exchange {
    pub(crate) fn start(
        response: reqwest::Response,
        decoder: Decoder,
        stream: bool,
    ) -> Result<Self, Proof> {
        check_response(&response, stream)?;
        Ok(Self {
            response,
            guard:Default::default(),refused:false,
            decoder: Some(decoder),
            pending: VecDeque::new(),
            #[cfg(feature = "fixtures")]
            pull: None,
        })
    }
}

#[cfg(test)]
mod tests;
