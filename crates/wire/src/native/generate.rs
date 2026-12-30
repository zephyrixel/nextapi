//! Native Gemini text only. Hold the frame containing finishReason and
//! cumulative usage until EOF, then release it through the settlement path.
use super::Content;
use crate::{
    DecodeError as Error,
    chat::{LIMITS, Part},
    sse::{FrameState, Signal},
};
use inference::chat::Usage;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reply {
    model_version: String,
    candidates: [Candidate; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    usage_metadata: Option<Meter>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Candidate {
    #[serde(default)]
    index: u32,
    content: Content,
    #[serde(skip_serializing_if = "Option::is_none")]
    finish_reason: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meter {
    prompt_token_count: u32,
    #[serde(default)]
    candidates_token_count: u32,
    #[serde(default)]
    thoughts_token_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    cached_content_token_count: Option<u32>,
    total_token_count: u32,
}

impl Meter {
    fn usage(&self) -> Result<Usage, Error> {
        let input = self.prompt_token_count;
        if self.total_token_count == 0
            || self.cached_content_token_count.is_some_and(|n| n > input)
            || input
                .checked_add(self.candidates_token_count)
                .and_then(|n| n.checked_add(self.thoughts_token_count))
                != Some(self.total_token_count)
        {
            return Err(Error::Malformed);
        }
        Ok(Usage {
            tier: None,
            input: Some(input),
            cache_written: None,
            cached_input: self.cached_content_token_count,
            total: self.total_token_count,
        })
    }
}

pub struct Parser {
    upstream: String,
    frames: FrameState,
    document: Vec<u8>,
    terminal: Option<Part>,
    previous: Option<Usage>,
}

impl Parser {
    pub fn new(upstream: &str) -> Self {
        Self {
            upstream: upstream.into(),
            frames: FrameState::default(),
            document: Vec::new(),
            terminal: None,
            previous: None,
        }
    }

    fn frame(&mut self, bytes: &[u8], model: &str, stream: bool) -> Result<Option<Part>, Error> {
        if self.terminal.is_some() {
            return Err(Error::EventOrder);
        }
        let mut reply: Reply = serde_json::from_slice(bytes).map_err(|_| Error::Malformed)?;
        let candidate = &reply.candidates[0];
        if reply.model_version != self.upstream
            || candidate.index != 0
            || candidate.content.role.as_deref() != Some("model")
            || candidate.content.parts.is_empty()
            || candidate.content.parts.iter().any(|p| p.text.is_empty())
        {
            return Err(Error::Malformed);
        }
        let meter = reply
            .usage_metadata
            .as_ref()
            .map(Meter::usage)
            .transpose()?;
        if let Some(current) = meter {
            if self.previous.is_some_and(|p| {
                current.total < p.total
                    || current.input != p.input
                    || current.cached_input != p.cached_input
            }) {
                return Err(Error::EventOrder);
            }
            self.previous = Some(current);
        }
        reply.model_version = model.into();
        let mut body = if stream {
            b"data: ".to_vec()
        } else {
            Vec::new()
        };
        serde_json::to_writer(&mut body, &reply).map_err(|_| Error::Malformed)?;
        if stream {
            body.extend_from_slice(b"\n\n");
        }
        match candidate.finish_reason.as_deref() {
            None if stream => Ok(Some(Part::Data(body))),
            Some("STOP" | "MAX_TOKENS") => {
                self.terminal = Some(Part::Final {
                    body,
                    units: meter.ok_or(Error::Truncated)?,
                });
                Ok(None)
            }
            _ => Err(Error::Truncated),
        }
    }

    pub fn push(&mut self, chunk: &[u8], model: &str, stream: bool) -> Result<Vec<Part>, Error> {
        let mut parts = Vec::new();
        if stream {
            for signal in self.frames.push(chunk, &LIMITS)? {
                match signal {
                    Signal::Comment => (),
                    Signal::Data { event: None, value } => {
                        parts.extend(self.frame(value.as_bytes(), model, true)?)
                    }
                    _ => return Err(Error::EventOrder),
                }
            }
        } else {
            if chunk.len() > LIMITS.total_bytes.saturating_sub(self.document.len()) {
                return Err(Error::SizeLimit);
            }
            self.document.extend_from_slice(chunk);
        }
        Ok(parts)
    }

    pub fn finish(mut self, model: &str, stream: bool) -> Result<Part, Error> {
        if stream {
            self.frames.finish()?;
        } else {
            let bytes = std::mem::take(&mut self.document);
            self.frame(&bytes, model, false)?;
        }
        self.terminal.ok_or(Error::Truncated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn partial_duplicate_or_inconsistent_terminal_never_completes() {
        let mut value = json!({"modelVersion":"upstream",
            "candidates":[{"content":{"role":"model","parts":[{"text":"one"}]}}]});
        let mut parser = Parser::new("upstream");
        let chunk = format!("data: {value}\n\n");
        for byte in chunk.as_bytes() {
            assert!(
                parser
                    .push(std::slice::from_ref(byte), "public", true)
                    .is_ok()
            );
        }
        assert!(parser.finish("public", true).is_err());
        value["candidates"][0]["finishReason"] = json!("STOP");
        value["usageMetadata"] =
            json!({"promptTokenCount":2,"candidatesTokenCount":1,"totalTokenCount":2});
        let mut parser = Parser::new("upstream");
        assert!(
            parser
                .push(format!("data: {value}\n\n").as_bytes(), "public", true)
                .is_err()
        );
        value["usageMetadata"]["totalTokenCount"] = json!(3);
        let mut parser = Parser::new("upstream");
        let chunk = format!("data: {value}\n\n");
        assert!(
            parser
                .push(chunk.as_bytes(), "public", true)
                .is_ok_and(|p| p.is_empty())
        );
        assert!(parser.push(chunk.as_bytes(), "public", true).is_err());
    }
}
