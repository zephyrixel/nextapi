use super::{Client, Result, audio, handle, json, send};
use reqwest::Method;
use serde_json::{Value, json};

pub async fn create(client: &Client, name: &str, bytes: Vec<u8>) -> Result<String> {
    let form = audio::sample("audio", bytes, Some(name.to_owned()))?;
    let reply = json(
        client
            .request(Method::POST, "/v1/custom-voices")?
            .multipart(form),
    )
    .await?;
    Ok(handle(reply.get("voice_id").unwrap_or(&reply["id"]))?.to_owned())
}

fn resource(remote: &str) -> Result<String> {
    Ok(format!(
        "/v1/custom-voices/{}",
        handle(&Value::String(remote.to_owned()))?
    ))
}

pub async fn change(client: &Client, remote: &str, name: Option<&str>) -> Result<()> {
    let path = resource(remote)?;
    let request = match name {
        Some(name) => client
            .request(Method::PATCH, &path)?
            .json(&json!({"name":name})),
        None => client.request(Method::DELETE, &path)?,
    };
    send(request).await?;
    Ok(())
}

pub async fn preview(client: &Client, remote: &str) -> Result<(&'static str, Vec<u8>)> {
    let req = client.request(Method::GET, &format!("{}/audio", resource(remote)?))?;
    audio::read_audio(send(req).await?).await
}
