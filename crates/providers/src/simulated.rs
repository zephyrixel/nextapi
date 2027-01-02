use super::{Decoder, Exchange, check_response};
use core_types::{AccountId, CallId};
use inference::chat::{Chat, Message, Proof};
use std::{collections::VecDeque, net::SocketAddr, time::Duration};
use wire::{
    chat::{Format, ResponseDecoder},
    messages,
};

#[derive(Clone)]
pub struct SimulatedConnector {
    network: reqwest::Client,
    endpoint: String,
    compatible: String,
    messages: String,
}

impl SimulatedConnector {
    pub fn local(address: SocketAddr) -> Result<Self, &'static str> {
        if !address.ip().is_loopback() {
            return Err("loopback required");
        }
        Ok(Self {
            network: outbound::client(Duration::from_secs(120)).map_err(|_| "model unavailable")?,
            messages: format!("http://{address}/compatible/v1/messages"),
            compatible: format!("http://{address}/compatible/v1/chat/completions"),
            endpoint: format!("http://{address}/v1/chat/completions"),
        })
    }

    // Chat has no way to place text between or after parallel calls.
    pub fn context_limit(platform: &str, format: Format, input: &Chat) -> Option<u32> {
        Self::supports_history(platform, format, input)
            .then(|| input.max_tokens.unwrap_or(30).max(30))
    }

    fn supports_history(platform: &str, format: Format, input: &Chat) -> bool {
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
        check_response(&response, input.stream, false)?;
        Ok(Exchange {
            wrapper: None,
            display: None,
            guard: Default::default(),
            refused: false,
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
            .post(format!("{}/continue", self.endpoint))
            .header("x-simulation-account", account.get())
            .header("x-simulation-call", call.get())
            .header("x-simulation-bound", next)
            .send()
            .await
            .map_err(|_| Proof::Unknown)?;
        check_response(&response, true, false)?;
        exchange.response = response;
        Ok(())
    }
}
