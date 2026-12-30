//! Translate the project-scoped envelope only. Public model names, tools and
//! usage are still checked by the normal Messages and Gemini decoders.
use crate::{
    connector::{Failure, Request},
    oauth::{Error, Provider, Tokens, read},
};
use core_types::CallId;
use inference::chat::Proof;
use serde_json::{Value, json};
use wire::{
    chat::LIMITS,
    sse::{FrameState, Signal},
};

pub(crate) fn from_messages(input: &Value) -> Option<Value> {
    if ["thinking", "cache_control"]
        .iter()
        .any(|k| input.get(k).is_some())
    {
        return None;
    }
    let mut request = json!({});
    if let Some(system) = input.get("system") {
        request["systemInstruction"] = json!({"parts":[{"text":system.as_str()?}]});
    }
    if let Some(n) = input.get("max_tokens") {
        request["generationConfig"] = json!({"maxOutputTokens":n})
    }
    if let Some(tools) = input.get("tools") {
        let mut functions = Vec::new();
        for tool in tools.as_array()? {
            if tool.get("cache_control").is_some() {
                return None;
            }
            let mut f = json!({"name":tool["name"],"parameters":tool["input_schema"]});
            if let Some(description) = tool.get("description") {
                f["description"] = description.clone()
            }
            functions.push(f);
        }
        request["tools"] = json!([{"functionDeclarations":functions}]);
        request["toolConfig"] = json!({"functionCallingConfig":{"mode":"VALIDATED"}});
    }
    let mut contents = Vec::new();
    let mut names = std::collections::BTreeMap::new();
    for message in input["messages"].as_array()? {
        let role = match message["role"].as_str()? {
            "user" => "user",
            "assistant" => "model",
            _ => return None,
        };
        let mut parts = Vec::new();
        if let Some(text) = message["content"].as_str() {
            parts.push(json!({"text":text}))
        } else {
            for block in message["content"].as_array()? {
                parts.push(match block["type"].as_str()?{
                    "text"=>json!({"text":block["text"]}),
                    "tool_use"=>{
                        names.insert(block["id"].as_str()?,block["name"].as_str()?);
                        json!({"functionCall":{"id":block["id"],"name":block["name"],"args":block["input"]}})
                    }
                    "tool_result"=>{
                        let id=block["tool_use_id"].as_str()?;
                        json!({"functionResponse":{"id":id,"name":names.remove(id)?,"response":{"result":block["content"]}}})
                    }
                    _=>return None,
                });
            }
        }
        contents.push(json!({"role":role,"parts":parts}));
    }
    request["contents"] = contents.into();
    Some(request)
}

impl Provider {
    pub(crate) async fn count_internal(
        &self,
        tokens: &Tokens,
        model: &crate::connector::Model,
        mut request: Value,
    ) -> Result<u32, Error> {
        request["model"] = format!("models/{}", model.upstream).into();
        let url = self
            .api
            .join("/v1internal:countTokens")
            .map_err(|_| Error::Invalid)?;
        let body = json!({"request":request});
        let reply = read(
            self.client
                .post(url)
                .bearer_auth(&tokens.access_token)
                .json(&body),
        )
        .await?;
        u32::try_from(reply["totalTokens"].as_u64().ok_or(Error::Invalid)?)
            .map_err(|_| Error::Invalid)
    }

    pub(crate) fn internal(
        &self,
        tokens: &Tokens,
        request: &Request,
        call: CallId,
        stream: bool,
        claude: bool,
    ) -> Result<(reqwest::RequestBuilder, bytes::Bytes), Failure> {
        let mut body: Value =
            serde_json::from_slice(&request.body).map_err(|_| Failure::NotSent)?;
        if claude {
            body = from_messages(&body).ok_or(Failure::NotSent)?
        }
        let path = if stream {
            "/v1internal:streamGenerateContent?alt=sse"
        } else {
            "/v1internal:generateContent"
        };
        let url = self.api.join(path).map_err(|_| Failure::NotSent)?;
        let mut envelope = json!({"project":self.config.project,"requestId":call.get().to_string(),
            "requestType":"agent","userAgent":"antigravity","model":request.upstream(),"request":body});
        if request.allow_ai_credits {
            envelope["enabledCreditTypes"] = json!(["GOOGLE_ONE_AI"])
        }
        let data = serde_json::to_vec(&envelope).map_err(|_| Failure::NotSent)?;
        Ok((
            self.client.post(url).bearer_auth(&tokens.access_token),
            data.into(),
        ))
    }
}

pub(crate) struct Reply {
    claude: bool,
    model: String,
    call: i64,
    input: Vec<u8>,
    frames: FrameState,
    index: usize,
    tools: bool,
    started: bool,
    pub(crate) credits: Option<u64>,
    pending: Vec<Value>,
}

impl Reply {
    pub fn new(claude: bool, call: CallId, model: &str) -> Self {
        Self {
            claude,
            model: model.into(),
            call: call.get(),
            input: Vec::new(),
            frames: FrameState::default(),
            index: 0,
            tools: false,
            started: false,
            credits: None,
            pending: Vec::new(),
        }
    }
    pub fn push(&mut self, chunk: &[u8], stream: bool) -> Result<Vec<u8>, Proof> {
        let mut out = Vec::new();
        if stream {
            for frame in self
                .frames
                .push(chunk, &LIMITS)
                .map_err(|_| Proof::Unknown)?
            {
                if let Signal::Data { value, .. } = frame {
                    self.frame(value.as_bytes(), true, &mut out)
                        .ok_or(Proof::Unknown)?;
                }
            }
        } else {
            if self.input.len() + chunk.len() > LIMITS.total_bytes {
                return Err(Proof::Unknown);
            }
            self.input.extend_from_slice(chunk);
        }
        Ok(out)
    }
    pub fn finish(&mut self, stream: bool) -> Result<Vec<u8>, Proof> {
        let mut out = Vec::new();
        if stream {
            self.frames.finish().map_err(|_| Proof::Unknown)?;
        } else {
            let bytes = std::mem::take(&mut self.input);
            self.frame(&bytes, false, &mut out).ok_or(Proof::Unknown)?;
        }
        Ok(out)
    }
    fn frame(&mut self, bytes: &[u8], stream: bool, out: &mut Vec<u8>) -> Option<()> {
        let envelope: Value = serde_json::from_slice(bytes).ok()?;
        if envelope.get("error").is_some() {
            return None;
        }
        let r = envelope.get("response")?;
        if let Some(n) = envelope.get("creditsConsumed") {
            let current = n.as_u64()?;
            if current > i64::MAX as u64 || self.credits.is_some_and(|previous| current < previous)
            {
                return None;
            }
            self.credits = Some(current);
        }
        if r.get("modelVersion").is_some_and(|m| m != &self.model) {
            return None;
        }
        if !self.claude {
            let mut reply = r.clone();
            reply["modelVersion"] = self.model.clone().into();
            if stream {
                out.extend_from_slice(b"data: ")
            }
            serde_json::to_writer(&mut *out, &reply).ok()?;
            if stream {
                out.extend_from_slice(b"\n\n")
            }
            return Some(());
        }
        let [candidate] = r["candidates"].as_array()?.as_slice() else {
            return None;
        };
        for part in candidate["content"]["parts"].as_array()? {
            let block = if let Some(text) = part["text"].as_str() {
                if part["thought"] == true {
                    json!({"type":"thinking","thinking":text,"signature":part["thoughtSignature"].as_str()?})
                } else {
                    json!({"type":"text","text":text})
                }
            } else {
                let fc = part.get("functionCall")?;
                self.tools = true;
                let id = fc["id"].as_str().map(str::to_owned).unwrap_or_else(|| {
                    format!("call-{}-{}", self.call, self.index + self.pending.len())
                });
                json!({"type":"tool_use","id":id,"name":fc["name"].as_str()?,"input":fc["args"].as_object()?})
            };
            self.pending.push(block);
        }
        let stop = match candidate["finishReason"].as_str() {
            Some("STOP") if self.tools => Some("tool_use"),
            Some("STOP") => Some("end_turn"),
            Some("MAX_TOKENS") => Some("max_tokens"),
            None if stream => None,
            _ => return None,
        };
        let usage = &r["usageMetadata"];
        if usage.is_null() && stop.is_none() && !self.started {
            return Some(());
        }
        let mut doc = json!({"type":"message","id":self.call.to_string(),"model":self.model,"role":"assistant","content":[]});
        if !self.started {
            let input = usage["promptTokenCount"].as_u64()?;
            let cached = usage["cachedContentTokenCount"]
                .as_u64()
                .unwrap_or_default();
            doc["usage"] = json!({"input_tokens":input.checked_sub(cached)?,"cache_read_input_tokens":cached,"output_tokens":0});
        }
        let mut output = 0;
        if stop.is_some() {
            let input = usage["promptTokenCount"].as_u64()?;
            output = usage["totalTokenCount"].as_u64()?.checked_sub(input)?;
            if usage["candidatesTokenCount"]
                .as_u64()
                .unwrap_or_default()
                .checked_add(usage["thoughtsTokenCount"].as_u64().unwrap_or_default())?
                != output
            {
                return None;
            }
        }
        if !stream {
            doc["content"] = std::mem::take(&mut self.pending).into();
            doc["stop_reason"] = json!(stop);
            doc["usage"]["output_tokens"] = output.into();
            return serde_json::to_writer(out, &doc).ok();
        }
        let mut emit = |v: Value| -> Option<()> {
            out.extend_from_slice(
                format!("event: {}\ndata: {v}\n\n", v["type"].as_str()?).as_bytes(),
            );
            Some(())
        };
        if !self.started {
            emit(json!({"type":"message_start","message":doc}))?;
            self.started = true;
        }
        for mut block in self.pending.drain(..) {
            let index = self.index;
            let deltas = match block["type"].as_str()? {
                "text" => {
                    let text = block["text"].take();
                    block["text"] = "".into();
                    vec![json!({"type":"text_delta","text":text})]
                }
                "tool_use" => {
                    let input = block["input"].take();
                    block["input"] = json!({});
                    vec![json!({"type":"input_json_delta","partial_json":input.to_string()})]
                }
                "thinking" => {
                    let text = block["thinking"].take();
                    let signature = block["signature"].take();
                    block["thinking"] = "".into();
                    block["signature"] = "".into();
                    vec![
                        json!({"type":"thinking_delta","thinking":text}),
                        json!({"type":"signature_delta","signature":signature}),
                    ]
                }
                _ => return None,
            };
            emit(json!({"type":"content_block_start","index":index,"content_block":block}))?;
            for delta in deltas {
                emit(json!({"type":"content_block_delta","index":index,"delta":delta}))?
            }
            emit(json!({"type":"content_block_stop","index":index}))?;
            self.index += 1;
        }
        if let Some(reason) = stop {
            emit(
                json!({"type":"message_delta","delta":{"stop_reason":reason},"usage":{"input_tokens":usage["promptTokenCount"].as_u64()?.checked_sub(usage["cachedContentTokenCount"].as_u64().unwrap_or_default())?,"output_tokens":output}}),
            )?;
            emit(json!({"type":"message_stop"}))?;
        }
        Some(())
    }
}
