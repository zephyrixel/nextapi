//! Opaque names are scoped to the original authorization. All upstream reads
//! and mutations still go through normal admission, egress and settlement.
use super::*;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use storage::pg::provider_objects::{Change, Object};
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
    State(app): State<Services>,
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
    run(app, headers, material, a.input()).await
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
    State(app): State<Services>,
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
    run(app, headers, material, a.input()).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Page {
    page_size: Option<i64>,
    page_token: Option<String>,
}

pub async fn list(
    State(app): State<Services>,
    material: Credential,
    Query(page): Query<Page>,
) -> Result<Json<Value>> {
    let i = material.authenticate(&app, "discovery", 300).await?;
    let size = page.page_size.unwrap_or(50);
    if !(1..=100).contains(&size) {
        return Err(ErrorCode::InvalidInput);
    }
    let before = page.page_token.as_deref().map(id).transpose()?;
    let rows = app
        .store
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
    State(app): State<Services>,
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
    run(app, headers, material, a.input()).await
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
    State(app): State<Services>,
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
    run(app, headers, material, a.input()).await
}

fn context(kind: &str, call: i64) -> String {
    format!("object/{kind}/{call}")
}

pub(super) async fn resolve(
    app: &Services,
    i: &chat::Invocation,
    input: &mut Input,
) -> Result<Option<Object>> {
    let (kind, call) = match &*input {
        Input::Generate { body, .. } if body.cached_content.is_some() => (
            "cache",
            id(body
                .cached_content
                .as_deref()
                .and_then(|s| s.strip_prefix("cachedContents/"))
                .ok_or(ErrorCode::InvalidInput)?)?,
        ),
        Input::Action(a) if a.reference.is_some() => (
            if a.kind == Kind::Interaction {
                "interaction"
            } else {
                "cache"
            },
            a.reference.ok_or(ErrorCode::InvalidInput)?,
        ),
        _ => return Ok(None),
    };
    let mut row = app
        .store
        .objects(i, kind, Some(call), None, 1)
        .await?
        .pop()
        .ok_or(ErrorCode::NotFound)?;
    if !input.model().is_empty() && input.model() != row.model {
        return Err(ErrorCode::Unsatisfied);
    }
    let config = app.integrations().ok_or(ErrorCode::Unsatisfied)?;
    let remote = std::str::from_utf8(config.open(context(kind, call).as_bytes(), &mut row.sealed)?)
        .map_err(|_| ErrorCode::Unavailable)?
        .to_owned();
    match input {
        Input::Generate { body, .. } => body.cached_content = Some(remote),
        Input::Action(a) => {
            a.model = row.model.clone();
            a.remote = Some(remote);
            a.version = row.version;
            a.stored_tokens = row.tokens.and_then(|n| u32::try_from(n).ok());
            if a.kind == Kind::Cache(Cache::Update) {
                let end: DateTime<Utc> = serde_json::from_value(a.body["expireTime"].clone())
                    .map_err(|_| ErrorCode::InvalidInput)?;
                a.seconds = u32::try_from((end - row.expires_at).num_milliseconds().max(0) + 999)
                    .map_err(|_| ErrorCode::InvalidInput)?
                    / 1000;
            }
        }
        _ => return Err(ErrorCode::InvalidInput),
    }
    Ok(Some(row))
}

impl Call {
    pub(super) fn capture_object(&self, lease: Lease, body: &mut Vec<u8>) -> Result<()> {
        let Input::Action(a) = &self.input else {
            return Ok(());
        };
        let call = lease.call.get();
        if !matches!(a.kind, Kind::Interaction | Kind::Cache(_)) {
            return Ok(());
        }
        let mut doc: Value = serde_json::from_slice(body).map_err(|_| ErrorCode::Upstream)?;
        let change = match a.kind {
            Kind::SystemOne | Kind::Tts | Kind::Stt | Kind::Realtime | Kind::Search(_) => {
                return Ok(());
            }
            Kind::Cache(Cache::Delete) => Change::Delete {
                id: a.reference.ok_or(ErrorCode::InvalidInput)?,
            },
            Kind::Cache(Cache::Get | Cache::Update) => {
                let id = a.reference.ok_or(ErrorCode::InvalidInput)?;
                doc["name"] = format!("cachedContents/{id}").into();
                let end: DateTime<Utc> = serde_json::from_value(doc["expireTime"].clone())
                    .map_err(|_| ErrorCode::Upstream)?;
                *body = serde_json::to_vec(&doc).map_err(|_| ErrorCode::Unavailable)?;
                if a.kind == Kind::Cache(Cache::Get) {
                    return Ok(());
                }
                if serde_json::from_value::<DateTime<Utc>>(a.body["expireTime"].clone()).ok()
                    != Some(end)
                {
                    return Err(ErrorCode::Upstream);
                }
                Change::Update {
                    id,
                    expires_at: end,
                }
            }
            Kind::Interaction | Kind::Cache(Cache::Create) => {
                let (kind, remote, expires_at, tokens) = if a.kind == Kind::Interaction {
                    let name = doc["id"]
                        .take()
                        .as_str()
                        .ok_or(ErrorCode::Upstream)?
                        .to_owned();
                    doc["id"] = call.to_string().into();
                    (
                        "interaction",
                        name,
                        Utc::now() + chrono::Duration::days(30),
                        None,
                    )
                } else {
                    let name = doc["name"]
                        .take()
                        .as_str()
                        .ok_or(ErrorCode::Upstream)?
                        .to_owned();
                    doc["name"] = format!("cachedContents/{call}").into();
                    let end: DateTime<Utc> = serde_json::from_value(doc["expireTime"].clone())
                        .map_err(|_| ErrorCode::Upstream)?;
                    let now = Utc::now();
                    if end <= now || end > now + chrono::Duration::seconds(i64::from(a.seconds) + 5)
                    {
                        return Err(ErrorCode::Upstream);
                    }
                    (
                        "cache",
                        name,
                        end,
                        doc["usageMetadata"]["totalTokenCount"].as_i64(),
                    )
                };
                let suffix = if kind == "cache" {
                    remote
                        .strip_prefix("cachedContents/")
                        .ok_or(ErrorCode::Upstream)?
                } else {
                    &remote
                };
                if suffix.is_empty()
                    || suffix.len() > 512
                    || !suffix
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                {
                    return Err(ErrorCode::Upstream);
                }
                let config = self.app.integrations().ok_or(ErrorCode::Unsatisfied)?;
                let sealed = config.seal(context(kind, call).as_bytes(), remote.into_bytes())?;
                *body = serde_json::to_vec(&doc).map_err(|_| ErrorCode::Unavailable)?;
                let upstream = match self.target.for_account(lease.account)? {
                    Target::Remote { request, .. } => request.upstream().to_owned(),
                    _ => return Err(ErrorCode::Unsatisfied),
                };
                Change::Create {
                    kind,
                    upstream,
                    sealed,
                    authorization_generation: self
                        .plan
                        .authorization(lease.account)
                        .ok_or(ErrorCode::Unsatisfied)?,
                    expires_at,
                    tokens,
                }
            }
        };
        self.object.set(change).map_err(|_| ErrorCode::Conflict)
    }
}
