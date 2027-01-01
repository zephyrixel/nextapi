use super::{Client, Failure, Result, handle, json, send};
use reqwest::{Method, StatusCode};
use serde_json::Value;

const ARK: &str = "/api/v3/contents/generations/tasks";

#[derive(Clone, Copy)]
pub enum Video {
    Seedance,
    Grok,
    Standard,
}

pub enum Status {
    Pending,
    Rejected,
    Complete(Value),
}

pub enum Submission {
    Accepted(String),
    Immediate(Value),
}

impl Video {
    fn path(self) -> &'static str {
        match self {
            Self::Seedance => ARK,
            _ => "/v1/videos",
        }
    }

    fn task_path(self, id: &str) -> Result<String> {
        let id = Value::String(id.to_owned());
        Ok(format!("{}/{}", self.path(), handle(&id)?))
    }

    pub async fn submit(
        self,
        client: &Client,
        operation: &str,
        model: &str,
        mut input: Value,
    ) -> Result<Submission> {
        let path = match self {
            Self::Seedance => self.path().to_owned(),
            _ => format!("{}/{operation}", self.path()),
        };
        input["model"] = model.into();
        let reply = json(client.request(Method::POST, &path)?.json(&input)).await?;
        if rejected(&reply) {
            return Err(Failure::Rejected);
        }
        let key = if matches!(self, Self::Seedance) {
            "id"
        } else {
            "request_id"
        };
        if matches!(self, Self::Grok) && reply.get(key).is_none() {
            return Ok(Submission::Immediate(reply));
        }
        Ok(Submission::Accepted(handle(&reply[key])?.to_owned()))
    }

    pub async fn query(self, client: &Client, id: &str) -> Result<Status> {
        let reply = json(client.request(Method::GET, &self.task_path(id)?)?).await?;
        Ok(match reply["status"].as_str() {
            _ if rejected(&reply) => Status::Rejected,
            Some("done" | "completed" | "succeeded") => Status::Complete(reply),
            _ => Status::Pending,
        })
    }

    pub async fn cancel(self, client: &Client, id: &str) -> Result<u16> {
        let reply = send(client.request(Method::DELETE, &self.task_path(id)?)?).await?;
        Ok(reply.status().as_u16())
    }

    pub fn confirmed_cancel(status: u16) -> bool {
        status == StatusCode::NO_CONTENT.as_u16()
    }

    pub async fn artifact(self, client: &Client, reply: &Value) -> Result<Vec<u8>> {
        client.video(reply, matches!(self, Self::Seedance)).await
    }
}

fn rejected(reply: &Value) -> bool {
    matches!(
        reply["status"].as_str(),
        Some("failed" | "cancelled" | "canceled" | "expired")
    )
}

pub fn resolution(reply: &Value) -> Option<&str> {
    reply["video"]["resolution"].as_str()
}

pub fn completion_tokens(reply: &Value) -> Option<u32> {
    reply["usage"]["completion_tokens"]
        .as_u64()?
        .try_into()
        .ok()
}

pub async fn understand(
    client: &Client,
    model: &str,
    prompt: &str,
    video: &[u8],
    max_tokens: Option<u32>,
) -> Result<(inference::media::ResponseUsage, Value)> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::json;
    let mut payload = json!({
        "model": model, "store": false, "input": [{"role":"user","content":[
            {"type":"input_text","text":prompt},
            {"type":"input_file","filename":"video.mp4",
             "file_data":format!("data:video/mp4;base64,{}", STANDARD.encode(video))}
        ]}]
    });
    if let Some(max_tokens) = max_tokens {
        payload["max_output_tokens"] = max_tokens.into();
    }
    let reply = super::json(
        client
            .request(Method::POST, "/v1/responses")?
            .json(&payload),
    )
    .await?;
    if reply["status"] != "completed" || reply["output"].as_array().is_none_or(Vec::is_empty) {
        return Err(Failure::Unknown);
    }
    let usage = &reply["usage"];
    let count = |value: &Value| {
        value
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Failure::Unknown)
    };
    let measured = inference::media::ResponseUsage {
        input: count(&usage["input_tokens"])?,
        output: count(&usage["output_tokens"])?,
        total: count(&usage["total_tokens"])?,
        cached: usage["input_tokens_details"]
            .get("cached_tokens")
            .map(count)
            .transpose()?,
    };
    Ok((measured, reply))
}
