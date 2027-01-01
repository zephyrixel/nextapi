use super::*;
use chrono::Utc;
use invoke::objects::Change;
use serde_json::Value;
use wire::native::action::{Cache, Kind};

fn context(kind: &str, call: i64) -> String {
    format!("object/{kind}/{call}")
}

pub(super) async fn resolve(
    app: &DriverConfig,
    i: &chat::Invocation,
    input: &mut Input,
) -> Result<Option<Binding>> {
    let Some((kind, call)) = wire::native::objects::reference(input) else {
        return Ok(None);
    };
    let call = call.ok_or(Error::InvalidInput)?;
    let mut row = app
        .provider_objects
        .objects(i, kind, Some(call), None, 1)
        .await?
        .pop()
        .ok_or(Error::NotFound)?;
    if !invoke::objects::model_matches(input.model(), &row.model) {
        return Err(Error::Unsatisfied);
    }
    let config = app.integrations().ok_or(Error::Unsatisfied)?;
    let remote = std::str::from_utf8(
        config
            .sealing
            .open(context(kind, call).as_bytes(), &mut row.sealed)?,
    )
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
                let end = wire::native::objects::requested_expiry(a).ok_or(Error::InvalidInput)?;
                a.seconds = invoke::objects::renewal_seconds(row.expires_at, end)
                    .ok_or(Error::InvalidInput)?;
            }
        }
        _ => return Err(Error::InvalidInput),
    }
    Ok(Some(row.binding))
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
                wire::native::objects::public_reference(&mut doc, "cache", id);
                let end = providers::objects::expiry(&doc).ok_or(Error::Upstream)?;
                *body = serde_json::to_vec(&doc).map_err(|_| Error::Unavailable)?;
                if a.kind == Kind::Cache(Cache::Get) {
                    return Ok(());
                }
                Change::renewal(id, wire::native::objects::requested_expiry(a), end)
                    .ok_or(Error::Upstream)?
            }
            Kind::Interaction | Kind::Cache(Cache::Create) => {
                let (kind, remote, expires_at, tokens) = if a.kind == Kind::Interaction {
                    let remote = providers::objects::interaction(&doc).ok_or(Error::Upstream)?;
                    (
                        "interaction",
                        remote,
                        invoke::objects::interaction_expiry(Utc::now()),
                        None,
                    )
                } else {
                    let (remote, end, tokens) =
                        providers::objects::cache(&doc).ok_or(Error::Upstream)?;
                    if !invoke::objects::cache_created(Utc::now(), end, a.seconds) {
                        return Err(Error::Upstream);
                    }
                    ("cache", remote, end, tokens)
                };
                if !invoke::objects::valid_remote(kind, remote) {
                    return Err(Error::Upstream);
                }
                let config = self
                    .execution
                    .deployment
                    .integrations()
                    .ok_or(Error::Unsatisfied)?;
                let sealed = config
                    .sealing
                    .seal(context(kind, call).as_bytes(), remote.as_bytes().to_vec())?;
                wire::native::objects::public_reference(&mut doc, kind, call);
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
