//! Opaque names are scoped to the original authorization. All upstream reads
//! and mutations still go through normal admission, egress and settlement.
use super::*;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use wire::native::{
    action::Cache,
    objects::{self, Create, Interaction},
};

pub async fn interact(
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
    material: Credential,
    headers: HeaderMap,
    Json(i): Json<Interaction>,
) -> Result<Response> {
    let previous = i.previous_interaction_id.as_deref().map(id).transpose()?;
    let input = i.input(previous).ok_or(ErrorCode::InvalidInput)?;
    run(engine, gate, headers, material, input).await
}

fn seconds(ttl: &str) -> Result<u32> {
    ttl.strip_suffix('s')
        .and_then(|s| s.parse().ok())
        .filter(|n| (1..=86400).contains(n))
        .ok_or(ErrorCode::InvalidInput)
}

pub async fn create(
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
    material: Credential,
    headers: HeaderMap,
    Json(i): Json<Create>,
) -> Result<Response> {
    let ttl = seconds(i.ttl.as_deref().unwrap_or("3600s"))?;
    let input = i.input(ttl).ok_or(ErrorCode::InvalidInput)?;
    run(engine, gate, headers, material, input).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Page {
    page_size: Option<i64>,
    page_token: Option<String>,
}

pub async fn list(
    State((gate, provider_objects)): State<(InvocationAccess, storage::PgProviderObjects)>,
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
        "name":format!("cachedContents/{}",r.binding.call.get()),"model":format!("models/{}",r.model),
        "expireTime":r.expires_at,"usageMetadata":{"totalTokenCount":r.tokens}
    })).collect::<Vec<_>>()});
    if rows.len() > size as usize {
        response["nextPageToken"] = rows[size as usize - 1]
            .binding
            .call
            .get()
            .to_string()
            .into()
    }
    Ok(Json(response))
}

pub async fn read(
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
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
    run(
        engine,
        gate,
        headers,
        material,
        objects::read(op, id(&name)?),
    )
    .await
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
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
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
    run(
        engine,
        gate,
        headers,
        material,
        objects::update(id(&name)?, expiry),
    )
    .await
}
