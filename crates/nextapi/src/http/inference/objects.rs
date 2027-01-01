//! Opaque names are scoped to the original authorization. All upstream reads
//! and mutations still go through normal admission, egress and settlement.
use super::*;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use wire::native::action::{Action, Cache, Kind};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interaction {
    model: String,
    input: String,
    previous_interaction_id: Option<String>,
    system_instruction: Option<String>,
    #[serde(default)]
    stream: bool,
    store: Option<bool>,
}

pub async fn interact(
    State(engine): State<crate::invoke::Inference>,
    State(gate): State<InvocationAccess>,
    material: Credential,
    headers: HeaderMap,
    Json(i): Json<Interaction>,
) -> Result<Response> {
    if i.stream || i.store == Some(false) || i.input.trim().is_empty() || i.input.len() > 65536 {
        return Err(ErrorCode::InvalidInput);
    }
    let mut body = json!({"input":i.input,"store":true});
    if let Some(system) = i.system_instruction {
        body["system_instruction"] = system.into()
    }
    let mut a = Action::new(Kind::Interaction, i.model, body);
    a.reference = i.previous_interaction_id.as_deref().map(id).transpose()?;
    run(engine, gate, headers, material, a.input()).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Create {
    model: String,
    display_name: Option<String>,
    contents: Vec<Content>,
    system_instruction: Option<Content>,
    ttl: Option<String>,
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Content {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    parts: Vec<Text>,
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Text {
    text: String,
}

fn seconds(ttl: &str) -> Result<u32> {
    ttl.strip_suffix('s')
        .and_then(|s| s.parse().ok())
        .filter(|n| (1..=86400).contains(n))
        .ok_or(ErrorCode::InvalidInput)
}

pub async fn create(
    State(engine): State<crate::invoke::Inference>,
    State(gate): State<InvocationAccess>,
    material: Credential,
    headers: HeaderMap,
    Json(i): Json<Create>,
) -> Result<Response> {
    if i.contents.is_empty()
        || i.contents.iter().chain(&i.system_instruction).any(|c| {
            c.role
                .as_deref()
                .is_some_and(|r| !matches!(r, "user" | "model" | "system"))
                || c.parts.is_empty()
                || c.parts.iter().any(|p| p.text.is_empty())
        })
    {
        return Err(ErrorCode::InvalidInput);
    }
    let model = i
        .model
        .strip_prefix("models/")
        .unwrap_or(&i.model)
        .to_owned();
    let ttl = seconds(i.ttl.as_deref().unwrap_or("3600s"))?;
    let mut body = json!({"contents":i.contents,"ttl":format!("{ttl}s")});
    if let Some(system) = i.system_instruction {
        body["systemInstruction"] = json!(system)
    }
    if let Some(name) = i.display_name {
        body["displayName"] = name.into()
    }
    let mut a = Action::new(Kind::Cache(Cache::Create), model, body);
    a.seconds = ttl;
    run(engine, gate, headers, material, a.input()).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Page {
    page_size: Option<i64>,
    page_token: Option<String>,
}

pub async fn list(
    State(gate): State<InvocationAccess>,
    State(provider_objects): State<storage::PgProviderObjects>,
    material: Credential,
    Query(page): Query<Page>,
) -> Result<Json<Value>> {
    let i = material.authenticate(&gate, "discovery", 300).await?;
    let size = page.page_size.unwrap_or(50);
    if !(1..=100).contains(&size) {
        return Err(ErrorCode::InvalidInput);
    }
    let before = page.page_token.as_deref().map(id).transpose()?;
    let rows = provider_objects
        .objects(&i, "cache", None, before, size + 1)
        .await?;
    let mut response = json!({"cachedContents":rows.iter().take(size as usize).map(|r|json!({
        "name":format!("cachedContents/{}",r.call_id),"model":format!("models/{}",r.model),
        "expireTime":r.expires_at,"usageMetadata":{"totalTokenCount":r.tokens}
    })).collect::<Vec<_>>()});
    if rows.len() > size as usize {
        response["nextPageToken"] = rows[size as usize - 1].call_id.to_string().into()
    }
    Ok(Json(response))
}

pub async fn read(
    State(engine): State<crate::invoke::Inference>,
    State(gate): State<InvocationAccess>,
    material: Credential,
    Path(name): Path<String>,
    method: axum::http::Method,
    headers: HeaderMap,
) -> Result<Response> {
    let op = if method == axum::http::Method::DELETE {
        Cache::Delete
    } else {
        Cache::Get
    };
    let mut a = Action::new(Kind::Cache(op), String::new(), json!({}));
    a.reference = Some(id(&name)?);
    run(engine, gate, headers, material, a.input()).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Patch {
    ttl: Option<String>,
    expire_time: Option<DateTime<Utc>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Mask {
    update_mask: Option<String>,
}
pub async fn update(
    State(engine): State<crate::invoke::Inference>,
    State(gate): State<InvocationAccess>,
    material: Credential,
    Path(name): Path<String>,
    headers: HeaderMap,
    Query(mask): Query<Mask>,
    Json(patch): Json<Patch>,
) -> Result<Response> {
    let now = Utc::now();
    let expiry = match (patch.ttl, patch.expire_time, mask.update_mask.as_deref()) {
        (Some(ttl), None, None | Some("ttl")) => {
            now + chrono::Duration::seconds(seconds(&ttl)?.into())
        }
        (None, Some(t), None | Some("expireTime"))
            if t > now && t <= now + chrono::Duration::days(1) =>
        {
            t
        }
        _ => return Err(ErrorCode::InvalidInput),
    };
    let mut a = Action::new(
        Kind::Cache(Cache::Update),
        String::new(),
        json!({"expireTime":expiry}),
    );
    a.reference = Some(id(&name)?);
    run(engine, gate, headers, material, a.input()).await
}
