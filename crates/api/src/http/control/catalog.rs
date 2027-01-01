use crate::http::{
    control::usage::ListQuery,
    dto::{NullableEdit, present},
    error::{Error, ErrorEnvelope},
    page::Page,
    response::tagged,
    session::{Admin, User, digest},
    write::{WriteRequest, authenticated, id, text, typed_id, typed_ids},
};
use application::catalog::{
    Account, Availability, Batches, Capabilities, Change, Edit, Group, NewGroup, Read, WakeAccount,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
};
use pool::resources::Scheduling;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

type Result<T> = std::result::Result<T, Error>;

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CapabilityQuery {
    pub group_id: Option<String>,
    pub operation: Option<String>,
}

#[utoipa::path(
    get, path = "/api/v2/capabilities", tag = "catalog", operation_id = "capabilities",
    params(CapabilityQuery),
    responses(
        (status = 200, body = CapabilityCatalog, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn capabilities<C: Capabilities>(
    State(catalog): State<C>,
    User(actor): User,
    Query(query): Query<CapabilityQuery>,
) -> Result<Response> {
    let operation = query.operation.as_deref().unwrap_or("chat");
    let profiles = crate::http::profiles::profiles(operation).ok_or(Error::Unsatisfied)?;
    let op = ::inference::CallOperation::named(operation).ok_or(Error::Unsatisfied)?;
    let meter = gateway::meter::spec(op);
    let groups = match query.group_id {
        Some(group) if actor.groups.contains(&id(&group)?) => vec![id(&group)?],
        Some(_) => return Err(Error::Forbidden),
        None => actor.groups,
    };
    let models = catalog
        .capabilities(actor.id, &groups, operation, meter)
        .await?;
    let strings = |values: &[&str]| values.iter().map(|s| (*s).to_owned()).collect();
    let mut entries = Vec::new();
    for row in models {
        let billable = row.billable;
        for profile in profiles {
            let value = op.limit(row.limit).to_string();
            entries.push(Capability {
                default_alias: (row.fallback && row.billable).then(|| "default".to_owned()),
                platform: row.platform.clone(),
                access_mode: row.access_mode.into(),
                operation: operation.into(),
                protocols: vec![operation.into()],
                transports: strings(profile.transports),
                models: vec![row.model.clone()],
                limits: vec![CapabilityLimit {
                    dimension: meter.name().into(),
                    unit: meter.unit().as_str().into(),
                    value,
                }],
                required_fields: strings(profile.required),
                optional_fields: strings(profile.optional),
                billable,
                exclusions: if billable {
                    vec![]
                } else {
                    vec!["missing_price".into()]
                },
            });
        }
    }
    let revision = hex::encode(digest(
        serde_json::to_vec(&entries).map_err(|_| Error::Unavailable)?,
    ));
    Ok(tagged(
        &revision,
        CapabilityCatalog {
            revision: revision.clone(),
            entries,
        },
    ))
}

#[utoipa::path(
    get, path = "/api/v2/admin/groups", tag = "catalog", operation_id = "listGroups",
    params(ListQuery),
    responses(
        (status = 200, body = Page<GroupView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_groups<C: Read>(
    State(catalog): State<C>,
    Admin(_): Admin,
) -> Result<Json<Page<GroupView>>> {
    Ok(Json(group_page(&catalog).await?))
}

pub async fn group_page(catalog: &impl Read) -> Result<Page<GroupView>> {
    Ok(catalog.groups(None).await?.into_iter().map(group).collect())
}

#[utoipa::path(
    post, path = "/api/v2/admin/groups", tag = "catalog", operation_id = "createGroup",
    params(("Idempotency-Key" = String, Header)),
    request_body = GroupCreate,
    responses(
        (status = 201, body = GroupView),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_group<C: Read, E: Edit, M: Availability>(
    State((catalog, admin, model_routes)): State<(C, E, M)>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<GroupCreate>,
) -> Result<(StatusCode, Json<GroupView>)> {
    Ok((
        StatusCode::CREATED,
        Json(
            add_group(
                &catalog,
                &admin,
                &model_routes,
                WriteRequest::console(&actor, &headers),
                body,
            )
            .await?,
        ),
    ))
}

pub async fn add_group(
    catalog: &impl Read,
    admin: &impl Edit,
    model_routes: &impl Availability,
    write: WriteRequest<'_>,
    body: GroupCreate,
) -> Result<GroupView> {
    if body.member_ids.is_empty()
        || !pool::resources::valid_group_models(
            body.mixed,
            body.platform.as_deref(),
            &body.models,
            &body.display_upstream,
            &body.adapters,
            |adapter, model| model_routes.adapter_model(adapter, model),
        )
        || !model_routes.group_platform(body.platform.as_deref())
    {
        return Err(Error::Unsatisfied);
    }
    let cmd = write.authenticated(None, &body)?;
    let id = admin
        .create_group(
            cmd,
            NewGroup {
                name: text(body.name)?,
                platform: body.platform.unwrap_or_else(|| "simulated".into()),
                models: body.models.into_iter().map(text).collect::<Result<_>>()?,
                members: typed_ids(&body.member_ids)?,
                mixed: body.mixed,
                adapters: body.adapters,
                display_upstream: body.display_upstream,
            },
        )
        .await?;
    group_view(catalog, id).await
}

pub async fn group_view(catalog: &impl Read, id: core_types::GroupId) -> Result<GroupView> {
    catalog
        .groups(Some(id))
        .await?
        .pop()
        .map(group)
        .ok_or(Error::NotFound)
}

#[utoipa::path(
    get, path = "/api/v2/admin/accounts", tag = "catalog", operation_id = "listAccounts",
    params(ListQuery),
    responses(
        (status = 200, body = Page<AccountView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_accounts<C: Read>(
    State(catalog): State<C>,
    Admin(_): Admin,
) -> Result<Json<Page<AccountView>>> {
    Ok(Json(account_page(&catalog).await?))
}

pub async fn account_page(catalog: &impl Read) -> Result<Page<AccountView>> {
    Ok(catalog
        .accounts(None)
        .await?
        .into_iter()
        .map(account)
        .collect())
}

#[utoipa::path(
    post, path = "/api/v2/admin/accounts", tag = "catalog", operation_id = "createAccount",
    params(("Idempotency-Key" = String, Header)),
    request_body = AccountCreate,
    responses(
        (status = 201, body = AccountView),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_account<C: Read, E: Edit, M: Availability>(
    State((catalog, admin, model_routes)): State<(C, E, M)>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<AccountCreate>,
) -> Result<(StatusCode, Json<AccountView>)> {
    if !model_routes.account_mode(&body.platform, &body.access_mode)
        || body.proxy_id.is_some()
        || body.parent_id.is_some()
        || body.group_ids.is_empty()
    {
        return Err(Error::Unsatisfied);
    }
    let cmd = authenticated(&actor, &headers, None, &body)?;
    let change = Change {
        direct: body.access_mode == "direct",
        platform: Some(body.platform),
        name: Some(text(body.name)?),
        enabled: Some(body.enabled),
        capacity: Some(capacity(body.capacity)?),
        groups: Some(typed_ids(&body.group_ids)?),
        cost: Some(multiplier(&body.cost_multiplier)?),
    };
    let id = admin.save_account(cmd, None, change).await?;
    Ok((StatusCode::CREATED, Json(account_view(&catalog, id).await?)))
}

#[utoipa::path(
    patch, path = "/api/v2/admin/accounts/{id}", tag = "catalog", operation_id = "updateAccount",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header), ("If-Match" = String, Header)),
    request_body = AccountPatch,
    responses(
        (status = 200, body = AccountView),
        (status = 412, body = ErrorEnvelope),
        (status = 428, body = ErrorEnvelope),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn update_account<C: Read, E: Edit, W: WakeAccount>(
    State((catalog, admin, waiting)): State<(C, E, W)>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<AccountPatch>,
) -> Result<Response> {
    let view = edit_account(
        &catalog,
        &admin,
        &waiting,
        WriteRequest::console(&actor, &headers),
        id,
        body,
    )
    .await?;
    Ok(tagged(&view.revision, &view))
}

pub async fn edit_account(
    catalog: &impl Read,
    admin: &impl Edit,
    waiting: &impl WakeAccount,
    write: WriteRequest<'_>,
    id: i64,
    body: AccountPatch,
) -> Result<AccountView> {
    if body.proxy_id.is_some() {
        return Err(Error::Unsatisfied);
    }
    let expected = write.revision()?;
    let cmd = write.authenticated(Some(id), &body)?;
    let change = Change {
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
    };
    let account = admin
        .save_account(cmd, Some((id, expected)), change)
        .await?;
    let view = account_view(catalog, account).await?;
    waiting.wake_account(account.get()).await;
    Ok(view)
}

#[utoipa::path(
    post, path = "/api/v2/admin/accounts/batch-preview", tag = "catalog", operation_id = "previewAccounts",
    request_body = BatchPreviewRequest,
    responses(
        (status = 200, body = BatchPreview),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn preview_accounts<B: Batches>(
    State(batches): State<B>,
    User(actor): User,
    Json(body): Json<BatchPreviewRequest>,
) -> Result<Json<BatchPreview>> {
    actor.require("batch")?;
    let Selection::Explicit { items } = body.selection else {
        return Err(Error::Unsatisfied);
    };
    if !(1..=100).contains(&items.len()) {
        return Err(Error::InvalidInput);
    }
    let accounts = items
        .iter()
        .map(|item| Ok((typed_id(&item.id)?, id(&item.revision)?)))
        .collect::<Result<Vec<_>>>()?;
    let batch = batches
        .preview_schedule(&actor, &accounts, scheduling(body.changes)?)
        .await?;
    Ok(Json(BatchPreview {
        snapshot: batch.id.to_string(),
        revision: actor.revision.to_string(),
        affected: batch.ids.len() as u32,
        expires_at: batch.expires_at.to_rfc3339(),
    }))
}

fn scheduling(patch: AccountPatch) -> Result<Scheduling> {
    if patch.name.is_some()
        || patch.group_ids.is_some()
        || patch.proxy_id.is_some()
        || patch.cost_multiplier.is_some()
        || (patch.capacity.is_none() && patch.enabled.is_none())
    {
        return Err(Error::Unsatisfied);
    }
    Ok(Scheduling {
        enabled: patch.enabled,
        ceiling: patch.capacity.map(capacity).transpose()?,
    })
}

#[utoipa::path(
    post, path = "/api/v2/admin/accounts/batches", tag = "catalog", operation_id = "changeAccounts",
    params(("Idempotency-Key" = String, Header)),
    request_body = BatchCommand,
    responses(
        (status = 200, body = Vec<BatchResult>),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn change_accounts<B: Batches, W: WakeAccount>(
    State((batches, waiting)): State<(B, W)>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<BatchCommand>,
) -> Result<Json<Vec<BatchResult>>> {
    actor.require("batch")?;
    let rev = id(&body.revision)?;
    if actor.revision != rev {
        return Err(Error::RevisionMismatch);
    }
    let cmd = authenticated(&actor, &headers, None, &body)?;
    let batch = batches
        .schedule(cmd, id(&body.snapshot)?, scheduling(body.changes)?)
        .await?;
    let mut results = Vec::new();
    for (id, revision) in batch.ids.into_iter().zip(batch.revisions) {
        waiting.wake_account(id).await;
        results.push(BatchResult {
            id: id.to_string(),
            revision: Some((revision + 1).to_string()),
            status: "applied".into(),
            code: None,
        });
    }
    Ok(Json(results))
}

fn capacity(value: u32) -> Result<i32> {
    value.try_into().map_err(|_| Error::InvalidInput)
}
pub fn multiplier(value: &str) -> Result<core_types::Amount> {
    ledger::charge::usd(value)
        .ok()
        .filter(|n| (0..=100_000_000).contains(&n.atoms()))
        .ok_or(Error::InvalidInput)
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
        access_mode: if matches!(row.platform.as_str(), "simulated" | "compatible") {
            "local"
        } else if row.direct {
            "direct"
        } else {
            "oauth"
        }
        .into(),
        platform: row.platform,
    }
}
pub async fn account_view(catalog: &impl Read, id: core_types::AccountId) -> Result<AccountView> {
    catalog
        .accounts(Some(id))
        .await?
        .pop()
        .map(account)
        .ok_or(Error::NotFound)
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}",tag="catalog",operation_id="getAccount",params(("id"=String,Path)),
 responses((status=200,body=AccountView),(status="default",body=ErrorEnvelope)))]
pub async fn get_account<C: Read>(
    State(catalog): State<C>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Response> {
    let view = account_view(&catalog, id.try_into().map_err(|_| Error::NotFound)?).await?;
    Ok(tagged(&view.revision, &view))
}

pub fn routes<C, E, M, D, B, W>(
    catalog: C,
    edit: E,
    availability: M,
    discovery: D,
    batches: B,
    wake: W,
) -> Router
where
    C: Read,
    E: Edit,
    M: Availability,
    D: Capabilities,
    B: Batches,
    W: WakeAccount,
{
    Router::new()
        .route(
            "/capabilities",
            get(capabilities::<D>).with_state(discovery),
        )
        .route(
            "/admin/groups",
            get(list_groups::<C>).with_state(catalog.clone()).merge(
                post(create_group::<C, E, M>).with_state((
                    catalog.clone(),
                    edit.clone(),
                    availability.clone(),
                )),
            ),
        )
        .route(
            "/admin/accounts",
            get(list_accounts::<C>).with_state(catalog.clone()).merge(
                post(create_account::<C, E, M>).with_state((
                    catalog.clone(),
                    edit.clone(),
                    availability,
                )),
            ),
        )
        .route(
            "/admin/accounts/{id}",
            get(get_account::<C>).with_state(catalog.clone()).merge(
                axum::routing::patch(update_account::<C, E, W>).with_state((
                    catalog,
                    edit,
                    wake.clone(),
                )),
            ),
        )
        .route(
            "/admin/accounts/batch-preview",
            post(preview_accounts::<B>).with_state(batches.clone()),
        )
        .route(
            "/admin/accounts/batches",
            post(change_accounts::<B, W>).with_state((batches, wake)),
        )
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Capability {
    /// The default alias is always billed as the listed model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_alias: Option<String>,
    pub platform: String,
    pub access_mode: String,
    pub operation: String,
    pub protocols: Vec<String>,
    pub transports: Vec<String>,
    pub models: Vec<String>,
    pub limits: Vec<CapabilityLimit>,
    pub required_fields: Vec<String>,
    pub optional_fields: Vec<String>,
    pub billable: bool,
    pub exclusions: Vec<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CapabilityLimit {
    pub dimension: String,
    pub unit: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CapabilityCatalog {
    pub revision: String,
    pub entries: Vec<Capability>,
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
#[serde(deny_unknown_fields)]
pub struct AccountCreate {
    pub name: String,
    pub platform: String,
    pub access_mode: String,
    pub group_ids: Vec<String>,
    pub proxy_id: Option<String>,
    pub capacity: u32,
    pub parent_id: Option<String>,
    pub cost_multiplier: String,
    pub enabled: bool,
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

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SelectedItem {
    pub id: String,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Selection {
    Explicit {
        items: Vec<SelectedItem>,
    },
    Snapshot {
        snapshot: String,
        exclude: Vec<String>,
    },
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchPreviewRequest {
    pub selection: Selection,
    pub changes: AccountPatch,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BatchPreview {
    pub snapshot: String,
    pub revision: String,
    pub affected: u32,
    pub expires_at: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchCommand {
    pub snapshot: String,
    pub revision: String,
    pub changes: AccountPatch,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BatchResult {
    pub id: String,
    pub status: String,
    #[schema(required = true)]
    pub code: Option<String>,
    #[schema(required = true)]
    pub revision: Option<String>,
}
