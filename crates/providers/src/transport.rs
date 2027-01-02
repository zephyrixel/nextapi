#[cfg(feature = "fixtures")]
use core_types::{AccountId, CallId};
use inference::chat::Proof;
use wire::native::{self, Input};
use wire::{
    chat::{Part, ResponseDecoder},
    messages, responses,
};

#[cfg(feature = "fixtures")]
#[path = "simulated.rs"]
pub mod simulated;

pub(crate) enum Decoder {
    Action(native::action::Parser),
    Embeddings(native::embeddings::Parser),
    Generate(native::generate::Parser),
    Chat(ResponseDecoder),
    Responses(responses::Parser),
    Messages(messages::Parser),
}

pub(crate) enum Wrapper {
    Bedrock(crate::bedrock::Events),
    Internal(Box<crate::antigravity::Reply>),
}

pub struct Exchange {
    wrapper: Option<Wrapper>,
    display: Option<String>,
    response: reqwest::Response,
    #[cfg(feature = "fixtures")]
    pull: Option<(AccountId, CallId)>,
    decoder: Option<Decoder>,
    chunk: bytes::Bytes,
    pending: std::vec::IntoIter<Part>,
}

fn check_response(response: &reqwest::Response, stream: bool, binary: bool) -> Result<(), Proof> {
    let media = if binary {
        "application/vnd.amazon.eventstream"
    } else if stream {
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

fn proof(error: wire::DecodeError) -> Proof {
    match error {
        wire::DecodeError::Refused => Proof::Rejected,
        _ => Proof::Unknown,
    }
}

impl Exchange {
    pub fn credits_consumed(&self) -> Option<u64> {
        match &self.wrapper {
            Some(Wrapper::Internal(reply)) => reply.credits,
            _ => None,
        }
    }
    pub async fn next(&mut self, input: &Input) -> Result<Part, Proof> {
        let model = self.display.as_deref().unwrap_or(input.model());
        loop {
            if let Some(part) = self.pending.next() {
                return Ok(part);
            }
            // Bound decoding work and queued output independently of HTTP chunk boundaries.
            let next = if self.chunk.is_empty() {
                self.response.chunk().await.map_err(|_| Proof::Unknown)?
            } else {
                Some(std::mem::take(&mut self.chunk))
            };
            match next {
                Some(mut chunk) => {
                    if chunk.len() > wire::chat::LIMITS.event_bytes {
                        self.chunk = chunk.split_off(wire::chat::LIMITS.event_bytes);
                    }
                    let chunk = match &mut self.wrapper {
                        Some(Wrapper::Bedrock(events)) => events.push(&chunk)?.into(),
                        Some(Wrapper::Internal(reply)) => {
                            reply.push(&chunk, input.stream())?.into()
                        }
                        None => chunk,
                    };
                    if chunk.is_empty() {
                        continue;
                    }
                    let parts = match self.decoder.as_mut().ok_or(Proof::Unknown)? {
                        Decoder::Action(d) => d.push(&chunk),
                        Decoder::Embeddings(decoder) => decoder.push(&chunk),
                        Decoder::Generate(decoder) => decoder.push(&chunk, model, input.stream()),
                        Decoder::Chat(decoder) => decoder.push(&chunk, model, input.stream()),
                        Decoder::Responses(decoder) => decoder.push(&chunk, model, input.stream()),
                        Decoder::Messages(decoder) => decoder.push(&chunk, model, input.stream()),
                    };
                    self.pending = parts.map_err(proof)?.into_iter();
                }
                None => {
                    match &mut self.wrapper {
                        Some(Wrapper::Bedrock(events)) => events.finish()?,
                        Some(Wrapper::Internal(reply)) => {
                            let bytes = reply.finish(input.stream())?;
                            if !bytes.is_empty() {
                                let parts = match self.decoder.as_mut().ok_or(Proof::Unknown)? {
                                    Decoder::Messages(d) => d.push(&bytes, model, input.stream()),
                                    Decoder::Generate(d) => d.push(&bytes, model, input.stream()),
                                    _ => return Err(Proof::Unknown),
                                }
                                .map_err(proof)?;
                                if !parts.is_empty() {
                                    return Err(Proof::Unknown);
                                }
                            }
                        }
                        None => {}
                    }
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
                        Decoder::Action(d) => d.finish(input),
                        Decoder::Embeddings(decoder) => decoder.finish(model),
                        Decoder::Generate(decoder) => decoder.finish(model, input.stream()),
                        Decoder::Chat(decoder) => decoder.finish(model, input.stream()),
                        Decoder::Responses(decoder) => decoder.finish(model, input.stream()),
                        Decoder::Messages(decoder) => decoder.finish(model, input.stream()),
                    }
                    .map_err(proof);
                }
            }
        }
    }
}

impl Exchange {
    pub(crate) fn wrapped(
        response: reqwest::Response,
        decoder: Decoder,
        stream: bool,
        wrapper: Option<Wrapper>,
        display: Option<String>,
    ) -> Result<Self, Proof> {
        check_response(
            &response,
            stream,
            matches!(wrapper, Some(Wrapper::Bedrock(_))),
        )?;
        Ok(Self {
            wrapper,
            display,
            response,
            decoder: Some(decoder),
            chunk: bytes::Bytes::new(),
            pending: Default::default(),
            #[cfg(feature = "fixtures")]
            pull: None,
        })
    }
}

#[cfg(test)]
mod tests;
