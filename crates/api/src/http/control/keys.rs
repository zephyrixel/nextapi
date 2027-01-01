use crate::http::{
    control::usage::ListQuery,
    dto::{Money, NullableEdit, datetime, present, usd_amount, usd_money},
    error::{Error, ErrorEnvelope},
    page::Page,
    response::tagged,
    session::{User, digest, random_value},
    write::{WriteRequest, id, text},
};
use access::Actor;
use application::keys::{Grant, GrantChange, Keys, NewGrant};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::get,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct KeyView {
    pub id: String,
    pub label: String,
    pub group_ids: Vec<String>,
    pub expires_at: Option<String>,
    /// Allowed IPv4/IPv6 hosts or networks, up to 64. Empty permits any source.
    pub address_policy: Vec<String>,
    pub quota: Option<Money>,
    pub active: bool,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct KeyCreated {
    pub identity: KeyView,
    /// Omitted on replay. Never part of a list or detail response.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyCreate {
    pub label: String,
    pub group_ids: Vec<String>,
    pub expires_at: Option<String>,
    /// Allowed IPv4/IPv6 hosts or networks, up to 64. Empty permits any source.
    pub address_policy: Vec<String>,
    pub quota: Option<Money>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyPatch {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub expires_at: Option<NullableEdit<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub quota: Option<NullableEdit<Money>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub label: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub group_ids: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub active: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub address_policy: Option<Vec<String>>,
}

#[utoipa::path(
    get, path = "/api/v2/keys", tag = "identity", operation_id = "listKeys",
    params(ListQuery),
    responses(
        (status = 200, body = Page<KeyView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_keys<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
) -> Result<Json<Page<KeyView>>> {
    Ok(Json(key_page(&identity, actor.id).await?))
}

pub async fn key_page(identity: &impl Keys, user: i64) -> Result<Page<KeyView>> {
    Ok(identity
        .keys(user, None)
        .await?
        .into_iter()
        .map(view)
        .collect())
}

#[utoipa::path(
    post, path = "/api/v2/keys", tag = "identity", operation_id = "createKey",
    params(("Idempotency-Key" = String, Header)),
    request_body = KeyCreate,
    responses(
        (status = 201, body = KeyCreated),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_key<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<KeyCreate>,
) -> Result<(StatusCode, Json<KeyCreated>)> {
    Ok((
        StatusCode::CREATED,
        Json(issue_key(&identity, WriteRequest::console(&actor, &headers), body).await?),
    ))
}

pub async fn issue_key(
    identity: &impl Keys,
    write: WriteRequest<'_>,
    body: KeyCreate,
) -> Result<KeyCreated> {
    let actor = write.actor;
    let cmd = write.authenticated(None, &body)?;
    let group = if body.group_ids.is_empty() {
        identity.default_group(actor.id).await?
    } else {
        member(actor, &body.group_ids)?
    };
    let expiry = body.expires_at.as_deref().map(datetime).transpose()?;
    let delivery = random_value();
    let (id, fresh) = identity
        .create_key(
            cmd,
            NewGrant {
                label: text(body.label)?,
                group,
                expiry,
                quota: body.quota.map(usd_amount).transpose()?,
                address_policy: networks(body.address_policy)?,
            },
            &digest(&delivery),
        )
        .await?;
    let identity = read(identity, actor.id, id).await?;
    Ok(KeyCreated {
        identity,
        delivery: fresh.then_some(delivery),
    })
}

#[utoipa::path(
    get, path = "/api/v2/keys/{id}", tag = "identity", operation_id = "getKey",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = KeyView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_key<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Response> {
    let key = read(&identity, actor.id, id).await?;
    Ok(tagged(&key.revision, &key))
}

#[utoipa::path(
    patch, path = "/api/v2/keys/{id}", tag = "identity", operation_id = "updateKey",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header), ("If-Match" = String, Header)),
    request_body = KeyPatch,
    responses(
        (status = 200, body = KeyView),
        (status = 412, body = ErrorEnvelope),
        (status = 428, body = ErrorEnvelope),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn update_key<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<KeyPatch>,
) -> Result<Response> {
    let view = edit_key(&identity, WriteRequest::console(&actor, &headers), id, body).await?;
    Ok(tagged(&view.revision, &view))
}

pub async fn edit_key(
    identity: &impl Keys,
    write: WriteRequest<'_>,
    id: i64,
    body: KeyPatch,
) -> Result<KeyView> {
    let actor = write.actor;
    let expected = write.revision()?;
    let cmd = write.authenticated(Some(id), &body)?;
    let group = body
        .group_ids
        .as_ref()
        .map(|v| member(actor, v))
        .transpose()?;
    let expiry = match body.expires_at {
        None => None,
        Some(NullableEdit::Clear {}) => Some(None),
        Some(NullableEdit::Set { value }) => Some(Some(datetime(&value)?)),
    };
    let quota = match body.quota {
        None => None,
        Some(NullableEdit::Clear {}) => Some(None),
        Some(NullableEdit::Set { value }) => Some(Some(usd_amount(value)?)),
    };
    let change = GrantChange {
        address_policy: body.address_policy.map(networks).transpose()?,
        quota,
        label: body.label.map(text).transpose()?,
        active: body.active,
        group,
        expiry,
        revoke: false,
    };
    identity.change_key(cmd, id, expected, change).await?;
    let key = read(identity, actor.id, id).await?;
    Ok(key)
}

#[utoipa::path(
    delete, path = "/api/v2/keys/{id}", tag = "identity", operation_id = "revokeKey",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header), ("If-Match" = String, Header)),
    responses(
        (status = 204),
        (status = 412, body = ErrorEnvelope),
        (status = 428, body = ErrorEnvelope),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn revoke_key<K: Keys>(
    State(identity): State<K>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    remove_key(&identity, WriteRequest::console(&actor, &headers), id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_key(identity: &impl Keys, write: WriteRequest<'_>, id: i64) -> Result<()> {
    let expected = write.revision()?;
    let cmd = write.authenticated(Some(id), &())?;
    let change = GrantChange {
        address_policy: None,
        label: None,
        active: Some(false),
        group: None,
        expiry: None,
        quota: None,
        revoke: true,
    };
    identity.change_key(cmd, id, expected, change).await?;
    Ok(())
}

fn member(actor: &Actor, groups: &[String]) -> Result<i64> {
    let [group] = groups else {
        return Err(Error::Unsatisfied);
    };
    let group = id(group)?;
    if !actor.groups.contains(&group) {
        return Err(Error::Forbidden);
    }
    Ok(group)
}
fn networks(entries: Vec<String>) -> Result<Vec<String>> {
    use ipnet::IpNet;
    if entries.len() > 64 {
        return Err(Error::InvalidInput);
    }
    entries
        .into_iter()
        .map(|raw| {
            let net = raw
                .parse::<IpNet>()
                .or_else(|_| raw.parse::<std::net::IpAddr>().map(IpNet::from))
                .map_err(|_| Error::InvalidInput)?;
            // Never silently broaden a host address to the containing subnet.
            if net != net.trunc() || net.addr() != net.addr().to_canonical() {
                return Err(Error::InvalidInput);
            }
            Ok(net.to_string())
        })
        .collect()
}

fn view(key: Grant) -> KeyView {
    KeyView {
        id: key.id.to_string(),
        label: key.label,
        group_ids: vec![key.group_id.to_string()],
        expires_at: key.expires_at.map(|t| t.to_rfc3339()),
        address_policy: key.address_policy,
        quota: key.quota.map(usd_money),
        active: key.active,
        revision: key.revision.to_string(),
    }
}
pub async fn read(identity: &impl Keys, user: i64, id: i64) -> Result<KeyView> {
    identity
        .keys(user, Some(id))
        .await?
        .pop()
        .map(view)
        .ok_or(Error::NotFound)
}

pub fn routes<K: Keys>(keys: K) -> Router {
    Router::new()
        .route(
            "/keys",
            get(list_keys::<K>)
                .post(create_key::<K>)
                .with_state(keys.clone()),
        )
        .route(
            "/keys/{id}",
            get(get_key::<K>)
                .patch(update_key::<K>)
                .delete(revoke_key::<K>)
                .with_state(keys),
        )
}
