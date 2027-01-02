use crate::http::{
    dto::{NullableEdit, present},
    error::Error,
    page::{self, ListQuery, Page, Snapshot},
    write::{WriteRequest, id, text, typed_ids},
};
use application::catalog::{
    Account, Availability, Change, Edit, Filter, Group, NewGroup, Read, WakeAccount, multiplier,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
type Result<T> = std::result::Result<T, Error>;

fn filter(q: ListQuery, snapshot: &Snapshot) -> Result<Filter> {
    let (from, until) = snapshot.window(&q)?;
    Ok(Filter {
        group: q.group_id.as_deref().map(id).transpose()?,
        model: q.model,
        from,
        until: Some(until),
        limit: snapshot.fetch_limit(),
        ..Default::default()
    })
}

pub async fn group_page(
    catalog: &impl Read,
    actor: &access::Actor,
    mut q: ListQuery,
) -> Result<Page<GroupView>> {
    let snapshot = q.snapshot("groups", actor.id, actor.revision)?;
    if q.status.is_some() {
        return Err(Error::InvalidInput);
    }
    let mut f = filter(q, &snapshot)?;
    if let Some(cursor) = &snapshot.before {
        let (order, position) = cursor.split_once('|').ok_or(Error::InvalidInput)?;
        f.after_order = Some(order.parse().map_err(|_| Error::InvalidInput)?);
        f.before = Some(page::position(position)?);
    }
    let rows = catalog.groups(f).await?;
    Ok(snapshot
        .page(rows.into_iter(), |g| {
            format!(
                "{}|{}|{}",
                g.sort_order,
                page::timestamp(g.created_at),
                g.id
            )
        })
        .map(group))
}

pub async fn add_group(
    catalog: &impl Read,
    admin: &impl Edit,
    model_routes: &impl Availability,
    write: WriteRequest<'_>,
    body: GroupCreate,
) -> Result<GroupView> {
    let cmd = write.authenticated(None, &body)?;
    let id = admin
        .create_group(
            cmd,
            NewGroup {
                name: text(body.name)?,
                platform: model_routes
                    .platform(body.platform.as_deref())
                    .group(body.platform)
                    .ok_or(Error::Unsatisfied)?,
                models: body.models.into_iter().map(text).collect::<Result<_>>()?,
                members: typed_ids(&body.member_ids)?,
                mixed: body.mixed,
                adapters: body.adapters,
                display_upstream: body.display_upstream,
            }
            .validate(model_routes)?,
        )
        .await?;
    group_view(catalog, id).await
}

pub async fn group_view(catalog: &impl Read, id: core_types::GroupId) -> Result<GroupView> {
    Ok(group(catalog.group(id).await?))
}

pub async fn account_page(
    catalog: &impl Read,
    actor: &access::Actor,
    mut q: ListQuery,
) -> Result<Page<AccountView>> {
    let snapshot = q.snapshot("accounts", actor.id, actor.revision)?;
    let enabled = match q.status.as_deref() {
        Some("enabled") => Some(true),
        Some("disabled") => Some(false),
        None => None,
        _ => return Err(Error::InvalidInput),
    };
    let rows = catalog
        .accounts(Filter {
            enabled,
            before: snapshot.before.as_deref().map(page::position).transpose()?,
            ..filter(q, &snapshot)?
        })
        .await?;
    Ok(snapshot
        .page(rows.into_iter(), |a| {
            format!("{}|{}", page::timestamp(a.created_at), a.id)
        })
        .map(account))
}

pub async fn edit_account(
    catalog: &impl Read,
    admin: &impl Edit,
    waiting: &WakeAccount,
    write: WriteRequest<'_>,
    id: i64,
    body: AccountPatch,
) -> Result<AccountView> {
    let expected = write.revision()?;
    let cmd = write.authenticated(Some(id), &body)?;
    Ok(account(
        body.decode()?
            .apply(cmd, (id, expected), admin, catalog, waiting)
            .await?,
    ))
}

impl AccountPatch {
    pub(crate) fn decode(self) -> Result<Change> {
        let body = self;
        if body.proxy_id.is_some() {
            return Err(Error::Unsatisfied);
        }
        Ok(Change {
            direct: false,
            platform: None,
            name: body.name.map(text).transpose()?,
            enabled: body.enabled,
            capacity: body.capacity.map(capacity).transpose()?,
            groups: body.group_ids.as_deref().map(typed_ids).transpose()?,
            cost: body
                .cost_multiplier
                .as_deref()
                .map(multiplier)
                .transpose()?,
        })
    }
}

pub(crate) fn capacity(value: u32) -> Result<i32> {
    value.try_into().map_err(|_| Error::InvalidInput)
}
fn group(row: Group) -> GroupView {
    GroupView {
        platform: row.platform,
        id: row.id.to_string(),
        name: row.name,
        revision: row.revision.to_string(),
        models: row.models,
        mixed: row.composite || !row.adapters.is_empty(),
        adapters: row.adapters.into_iter().collect(),
        display_upstream: row.display_upstream,
    }
}
fn account(row: Account) -> AccountView {
    AccountView {
        id: row.id.to_string(),
        name: row.name,
        revision: row.revision.to_string(),
        enabled: row.enabled,
        capacity: row.ceiling as u32,
        capacity_id: row.parent_id.unwrap_or(row.id).to_string(),
        group_ids: row.groups.iter().map(i64::to_string).collect(),
        proxy_id: None,
        parent_id: row.parent_id.map(|id| id.to_string()),
        quota_dimension: row.quota_dimension,
        configured: row.configured,
        cost_multiplier: Some(row.cost),
        access_mode: pool::resources::access_mode(&row.platform, row.direct).into(),
        platform: row.platform,
    }
}
pub async fn account_view(catalog: &impl Read, id: core_types::AccountId) -> Result<AccountView> {
    Ok(account(catalog.account(id).await?))
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct GroupCreate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    pub name: String,
    pub models: Vec<String>,
    pub member_ids: Vec<String>,
    pub mixed: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub adapters: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub display_upstream: Vec<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct GroupView {
    pub platform: String,
    pub id: String,
    pub name: String,
    pub models: Vec<String>,
    pub mixed: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub adapters: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub display_upstream: Vec<String>,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AccountView {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub access_mode: String,
    pub group_ids: Vec<String>,
    pub proxy_id: Option<String>,
    pub capacity: u32,
    pub capacity_id: String,
    pub quota_dimension: String,
    pub parent_id: Option<String>,
    pub cost_multiplier: Option<String>,
    pub configured: bool,
    pub enabled: bool,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountPatch {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub name: Option<String>,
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
    pub proxy_id: Option<NullableEdit<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub capacity: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub enabled: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schema(nullable = false)]
    pub cost_multiplier: Option<String>,
}
