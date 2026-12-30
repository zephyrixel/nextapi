use core_types::{AccountId, CallId};
use inference::chat::{Chat, Message, Proof};
use std::{collections::VecDeque, net::SocketAddr, time::Duration};
use wire::{
    chat::{Format, Part, ResponseDecoder},
    messages,
};

pub struct SimulatedConnector {
    network: crate::Network,
    endpoint: String,
    compatible: String,
    messages: String,
}

enum Decoder {
    Chat(ResponseDecoder),
    Messages(messages::Parser),
}

pub struct Exchange {
    response: reqwest::Response,
    pull: Option<(AccountId, CallId)>,
    decoder: Option<Decoder>,
    pending: VecDeque<Part>,
}

impl SimulatedConnector {
    pub fn local(address: SocketAddr) -> Result<Self, crate::TransportFailure> {
        if !address.ip().is_loopback() {
            return Err(crate::TransportFailure::AddressDenied);
        }
        Ok(Self {
            network: crate::Network::new(Duration::from_secs(3))?,
            messages: format!("http://{address}/compatible/v1/messages"),
            compatible: format!("http://{address}/compatible/v1/chat/completions"),
            endpoint: format!("http://{address}/v1/chat/completions"),
        })
    }

    // Chat has no way to place text between or after parallel calls.
    pub fn supports_history(platform: &str, format: Format, input: &Chat) -> bool {
        if !matches!(platform, "compatible" | "simulated") {
            return false;
        }
        (platform == "compatible" && format == Format::Messages)
            || !input.messages.iter().any(|message| matches!(message,
                Message::Assistant { text_blocks, .. } if text_blocks.iter().any(|b| b.after_calls > 0)))
    }

    pub async fn open(
        &self,
        account: AccountId,
        call: CallId,
        platform: &str,
        input: &Chat,
        format: Format,
    ) -> Result<Exchange, Proof> {
        let (endpoint, body, decoder) = match platform {
            "compatible" if format == Format::Messages => (
                &self.messages,
                messages::request(input).map_err(|_| Proof::NotSent)?,
                Decoder::Messages(messages::Parser::new(call.get(), &input.tools)),
            ),
            "compatible" | "simulated" if Self::supports_history(platform, format, input) => (
                if platform == "simulated" {
                    &self.endpoint
                } else {
                    &self.compatible
                },
                serde_json::to_vec(input).map_err(|_| Proof::NotSent)?,
                Decoder::Chat(ResponseDecoder::new(format, call.get(), &input.tools)),
            ),
            _ => return Err(Proof::NotSent),
        };
        let response = self
            .network
            .client
            .post(endpoint)
            .header("content-type", "application/json")
            .header("x-simulation-account", account.get())
            .header("x-simulation-call", call.get())
            .body(body)
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    Proof::NotSent
                } else {
                    Proof::Unknown
                }
            })?;
        // Only the simulator's explicit rejection attests no execution.
        if response.status() == 429
            && response
                .headers()
                .get("x-execution")
                .is_some_and(|v| v == "rejected")
        {
            return Err(Proof::Rejected);
        }
        check_response(&response, input.stream)?;
        Ok(Exchange {
            response,
            pull: (platform == "simulated" && input.stream).then_some((account, call)),
            decoder: Some(decoder),
            pending: VecDeque::new(),
        })
    }

    /// The simulator must stop at a checkpoint until this explicit pull.
    /// A provider never supplies the destination of a continuation.
    pub async fn resume(&self, exchange: &mut Exchange, next: u32) -> Result<(), Proof> {
        let (account, call) = exchange.pull.ok_or(Proof::Unknown)?;
        let response = self
            .network
            .client
            .post(format!("{}/continue", self.endpoint))
            .header("x-simulation-account", account.get())
            .header("x-simulation-call", call.get())
            .header("x-simulation-bound", next)
            .send()
            .await
            .map_err(|_| Proof::Unknown)?;
        check_response(&response, true)?;
        exchange.response = response;
        Ok(())
    }
}

fn check_response(response: &reqwest::Response, stream: bool) -> Result<(), Proof> {
    let media = if stream {
        "text/event-stream"
    } else {
        "application/json"
    };
    if response.status() != 200
        || response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            != Some(media)
    {
        return Err(Proof::Unknown);
    }
    Ok(())
}

impl Exchange {
    pub async fn next(&mut self, input: &Chat) -> Result<Part, Proof> {
        loop {
            if let Some(part) = self.pending.pop_front() {
                return Ok(part);
            }
            match self.response.chunk().await.map_err(|_| Proof::Unknown)? {
                Some(chunk) => {
                    let parts = match self.decoder.as_mut().ok_or(Proof::Unknown)? {
                        Decoder::Chat(decoder) => decoder.push(&chunk, &input.model, input.stream),
                        Decoder::Messages(decoder) => {
                            decoder.push(&chunk, &input.model, input.stream)
                        }
                    };
                    self.pending.extend(parts.map_err(|_| Proof::Unknown)?);
                }
                None => {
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
                        return decoder
                            .checkpoint(next, input.max_tokens.unwrap_or(30))
                            .map_err(|_| Proof::Unknown);
                    }
                    return match self.decoder.take().ok_or(Proof::Unknown)? {
                        Decoder::Chat(decoder) => decoder.finish(&input.model, input.stream),
                        Decoder::Messages(decoder) => decoder.finish(&input.model, input.stream),
                    }
                    .map_err(|_| Proof::Unknown);
                }
            }
        }
    }
}
