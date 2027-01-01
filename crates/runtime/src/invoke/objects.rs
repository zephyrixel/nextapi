use super::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use storage::pg::provider_objects::Change;
use wire::native::action::{Cache, Kind};

fn context(kind: &str, call: i64) -> String {
    format!("object/{kind}/{call}")
}

pub(super) async fn resolve(
    app: &DriverConfig,
    i: &chat::Invocation,
    input: &mut Input,
) -> Result<Option<Binding>> {
    let (kind, call) = match &*input {
        Input::Generate { body, .. } if body.cached_content.is_some() => (
            "cache",
            body.cached_content
                .as_deref()
                .and_then(|s| s.strip_prefix("cachedContents/"))
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|&id| id > 0)
                .ok_or(Error::InvalidInput)?,
        ),
        Input::Action(a) if a.reference.is_some() => (
            if a.kind == Kind::Interaction {
                "interaction"
            } else {
                "cache"
            },
            a.reference.ok_or(Error::InvalidInput)?,
        ),
        _ => return Ok(None),
    };
    let mut row = app
        .provider_objects
        .objects(i, kind, Some(call), None, 1)
        .await?
        .pop()
        .ok_or(Error::NotFound)?;
    if !input.model().is_empty() && input.model() != row.model {
        return Err(Error::Unsatisfied);
    }
    let config = app.integrations().ok_or(Error::Unsatisfied)?;
    let remote = std::str::from_utf8(config.open(context(kind, call).as_bytes(), &mut row.sealed)?)
        .map_err(|_| Error::Unavailable)?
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
                    .map_err(|_| Error::InvalidInput)?;
                a.seconds = u32::try_from((end - row.expires_at).num_milliseconds().max(0) + 999)
                    .map_err(|_| Error::InvalidInput)?
                    / 1000;
            }
        }
        _ => return Err(Error::InvalidInput),
    }
    Ok(Some(Binding {
        call: row.call_id.try_into()?,
        account: row.account_id.try_into()?,
        generation: row.authorization_generation,
        upstream: row.upstream,
    }))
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
        let mut doc: Value = serde_json::from_slice(body).map_err(|_| Error::Upstream)?;
        let change = match a.kind {
            Kind::SystemOne | Kind::Tts | Kind::Stt | Kind::Realtime | Kind::Search(_) => {
                return Ok(());
            }
            Kind::Cache(Cache::Delete) => Change::Delete {
                id: a.reference.ok_or(Error::InvalidInput)?,
            },
            Kind::Cache(Cache::Get | Cache::Update) => {
                let id = a.reference.ok_or(Error::InvalidInput)?;
                doc["name"] = format!("cachedContents/{id}").into();
                let end: DateTime<Utc> = serde_json::from_value(doc["expireTime"].clone())
                    .map_err(|_| Error::Upstream)?;
                *body = serde_json::to_vec(&doc).map_err(|_| Error::Unavailable)?;
                if a.kind == Kind::Cache(Cache::Get) {
                    return Ok(());
                }
                if serde_json::from_value::<DateTime<Utc>>(a.body["expireTime"].clone()).ok()
                    != Some(end)
                {
                    return Err(Error::Upstream);
                }
                Change::Update {
                    id,
                    expires_at: end,
                }
            }
            Kind::Interaction | Kind::Cache(Cache::Create) => {
                let (kind, remote, expires_at, tokens) = if a.kind == Kind::Interaction {
                    let name = doc["id"].take().as_str().ok_or(Error::Upstream)?.to_owned();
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
                        .ok_or(Error::Upstream)?
                        .to_owned();
                    doc["name"] = format!("cachedContents/{call}").into();
                    let end: DateTime<Utc> = serde_json::from_value(doc["expireTime"].clone())
                        .map_err(|_| Error::Upstream)?;
                    let now = Utc::now();
                    if end <= now || end > now + chrono::Duration::seconds(i64::from(a.seconds) + 5)
                    {
                        return Err(Error::Upstream);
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
                        .ok_or(Error::Upstream)?
                } else {
                    &remote
                };
                if suffix.is_empty()
                    || suffix.len() > 512
                    || !suffix
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                {
                    return Err(Error::Upstream);
                }
                let config = self.app.integrations().ok_or(Error::Unsatisfied)?;
                let sealed = config.seal(context(kind, call).as_bytes(), remote.into_bytes())?;
                *body = serde_json::to_vec(&doc).map_err(|_| Error::Unavailable)?;
                let upstream = match self.target.for_account(lease.account)? {
                    Target::Remote { request, .. } => request.upstream().to_owned(),
                    #[cfg(feature = "fixtures")]
                    Target::Fixture(_) => return Err(Error::Unsatisfied),
                };
                Change::Create {
                    kind,
                    upstream,
                    sealed,
                    authorization_generation: self
                        .plan
                        .authorization(lease.account)
                        .ok_or(Error::Unsatisfied)?,
                    expires_at,
                    tokens,
                }
            }
        };
        self.object.set(change).map_err(|_| Error::Conflict)
    }
}
