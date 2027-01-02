use super::{Client, Failure, Result, handle, json, send};
use inference::media::VideoProtocol;
use reqwest::{Method, StatusCode};
use serde_json::Value;

const ARK: &str = "/api/v3/contents/generations/tasks";

pub enum Status {
    Pending,
    Rejected,
    Complete(Value),
}

pub enum Submission {
    Accepted(String),
    Immediate(Value),
}

fn path(protocol: VideoProtocol) -> &'static str {
    match protocol {
        VideoProtocol::Seedance => ARK,
        _ => "/v1/videos",
    }
}

fn task_path(protocol: VideoProtocol, id: &str) -> Result<String> {
    let id = Value::String(id.to_owned());
    Ok(format!("{}/{}", path(protocol), handle(&id)?))
}

pub async fn submit(
    protocol: VideoProtocol,
    client: &Client,
    operation: &str,
    model: &str,
    mut input: Value,
) -> Result<Submission> {
    let path = match protocol {
        VideoProtocol::Seedance => path(protocol).to_owned(),
        _ => format!("{}/{operation}", path(protocol)),
    };
    input["model"] = model.into();
    let reply = json(client.request(Method::POST, &path)?.json(&input)).await?;
    if rejected(&reply) {
        return Err(Failure::Rejected);
    }
    let key = if matches!(protocol, VideoProtocol::Seedance) {
        "id"
    } else {
        "request_id"
    };
    if matches!(protocol, VideoProtocol::Grok) && reply.get(key).is_none() {
        return Ok(Submission::Immediate(reply));
    }
    Ok(Submission::Accepted(handle(&reply[key])?.to_owned()))
}

pub async fn query(protocol: VideoProtocol, client: &Client, id: &str) -> Result<Status> {
    let reply = json(client.request(Method::GET, &task_path(protocol, id)?)?).await?;
    Ok(match reply["status"].as_str() {
        _ if rejected(&reply) => Status::Rejected,
        Some("done" | "completed" | "succeeded") => Status::Complete(reply),
        _ => Status::Pending,
    })
}

pub async fn cancel(protocol: VideoProtocol, client: &Client, id: &str) -> Result<u16> {
    let reply = send(client.request(Method::DELETE, &task_path(protocol, id)?)?).await?;
    Ok(reply.status().as_u16())
}

pub fn confirmed_cancel(status: u16) -> bool {
    status == StatusCode::NO_CONTENT.as_u16()
}

pub async fn artifact(protocol: VideoProtocol, client: &Client, reply: &Value) -> Result<Vec<u8>> {
    client
        .video(reply, matches!(protocol, VideoProtocol::Seedance))
        .await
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

pub fn encode(
    input: inference::media::VideoInput,
    prompt: &str,
    height: u16,
    duration: u32,
    file: Option<Vec<u8>>,
) -> Value {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use inference::media::VideoInput;
    use serde_json::json;
    let mut body = match input {
        VideoInput::Grok => return json!({"duration":duration,"prompt":prompt}),
        VideoInput::Seedance {
            ratio,
            generate_audio,
            watermark,
        } => json!({
            "content":[{"type":"text","text":prompt}],"ratio":ratio,"generate_audio":generate_audio,"watermark":watermark
        }),
        VideoInput::Standard { aspect_ratio, edit } => {
            let mut body = json!({"prompt":prompt});
            if let Some(bytes) = file {
                body["video"] =
                    json!({"url":format!("data:video/mp4;base64,{}",STANDARD.encode(bytes))});
            }
            if edit {
                return body;
            }
            if let Some(ratio) = aspect_ratio {
                body["aspect_ratio"] = ratio.into();
            }
            body
        }
    };
    body["duration"] = duration.into();
    body["resolution"] = format!("{height}p").into();
    body
}
