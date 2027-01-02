use crate::http::{
    dto::{Money, NullableEdit, datetime, present, usd_amount, usd_money},
    error::Error,
    page::Page,
    session::{digest, random_value},
    write::{WriteRequest, ids, text},
};
use application::keys::{self, Grant, GrantChange, Keys, NewGrant};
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

pub async fn key_page(identity: &impl Keys, user: i64) -> Result<Page<KeyView>> {
    Ok(identity
        .keys(user, None)
        .await?
        .into_iter()
        .map(view)
        .collect())
}

pub async fn issue_key(
    identity: &impl Keys,
    write: WriteRequest<'_>,
    body: KeyCreate,
) -> Result<KeyCreated> {
    let actor = write.actor;
    let cmd = write.authenticated(None, &body)?;
    let group = keys::initial_group(identity, actor, &ids(&body.group_ids)?).await?;
    let expiry = body.expires_at.as_deref().map(datetime).transpose()?;
    let delivery = random_value();
    let (grant, delivery) = keys::issue(
        identity,
        cmd,
        NewGrant {
            label: text(body.label)?,
            group,
            expiry,
            quota: body.quota.map(usd_amount).transpose()?,
            address_policy: networks(body.address_policy)?,
        },
        &digest(&delivery),
        delivery,
    )
    .await?;
    Ok(KeyCreated {
        identity: view(grant),
        delivery,
    })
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
        .map(|v| Ok::<_, Error>(keys::member(actor, &ids(v)?)?))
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

pub async fn remove_key(identity: &impl Keys, write: WriteRequest<'_>, id: i64) -> Result<()> {
    let expected = write.revision()?;
    let cmd = write.authenticated(Some(id), &())?;
    identity
        .change_key(cmd, id, expected, GrantChange::revoke())
        .await?;
    Ok(())
}

fn networks(entries: Vec<String>) -> Result<Vec<String>> {
    access::keys::networks(entries).ok_or(Error::InvalidInput)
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
