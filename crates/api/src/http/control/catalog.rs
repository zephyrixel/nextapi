use crate::http::shared::catalog::*;
use crate::http::{
    Operation,
    error::{Error, ErrorEnvelope},
    page::{ListQuery, Page},
    response::tagged,
    session::{Admin, User, digest},
    write::{WriteRequest, authenticated, id, text, typed_id, typed_ids},
};
use application::catalog::{Availability, Batches, Change, Edit, Read, WakeAccount};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

type Capabilities =
    Operation<(i64, Vec<i64>, String, ledger::MeterSpec), Vec<gateway::discovery::Capability>>;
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
pub async fn capabilities(
    State(catalog): State<Capabilities>,
    User(actor): User,
    Query(query): Query<CapabilityQuery>,
) -> Result<Response> {
    let operation = query.operation.as_deref().unwrap_or("chat");
    let profiles = wire::profiles::for_operation(operation).ok_or(Error::Unsatisfied)?;
    let op = ::inference::CallOperation::named(operation).ok_or(Error::Unsatisfied)?;
    let meter = gateway::meter::spec(op);
    let groups = match query.group_id {
        Some(group) => vec![actor.require_group(id(&group)?)?],
        None => actor.groups,
    };
    let models = catalog((actor.id, groups, operation.to_owned(), meter)).await?;
    let strings = |values: &[&str]| values.iter().map(|s| (*s).to_owned()).collect();
    let mut entries = Vec::new();
    for row in models {
        let billable = row.billable;
        for profile in profiles {
            let value = op.limit(row.limit).to_string();
            entries.push(Capability {
                default_alias: row.default_alias.then(|| "default".to_owned()),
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
    Admin(actor): Admin,
    Query(q): Query<ListQuery>,
) -> Result<Json<Page<GroupView>>> {
    Ok(Json(group_page(&catalog, &actor, q).await?))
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
    Admin(actor): Admin,
    Query(q): Query<ListQuery>,
) -> Result<Json<Page<AccountView>>> {
    Ok(Json(account_page(&catalog, &actor, q).await?))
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
    let direct = model_routes
        .platform(Some(&body.platform))
        .account(
            &body.platform,
            &body.access_mode,
            body.parent_id.is_some(),
            body.proxy_id.is_some(),
            body.group_ids.len(),
        )
        .ok_or(Error::Unsatisfied)?;
    let cmd = authenticated(&actor, &headers, None, &body)?;
    let change = Change {
        direct,
        platform: Some(body.platform),
        name: Some(text(body.name)?),
        enabled: Some(body.enabled),
        capacity: Some(capacity(body.capacity)?),
        groups: Some(typed_ids(&body.group_ids)?),
        cost: Some(application::catalog::multiplier(&body.cost_multiplier)?),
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
pub async fn update_account<C: Read, E: Edit>(
    State((catalog, admin, waiting)): State<(C, E, WakeAccount)>,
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
    if !pool::resources::valid_batch_size(items.len()) {
        return Err(Error::InvalidInput);
    }
    let accounts = items
        .iter()
        .map(|item| Ok((typed_id(&item.id)?, id(&item.revision)?)))
        .collect::<Result<Vec<_>>>()?;
    let batch = batches
        .preview_schedule(&actor, &accounts, body.changes.decode()?.scheduling()?)
        .await?;
    Ok(Json(BatchPreview {
        snapshot: batch.id.to_string(),
        revision: actor.revision.to_string(),
        affected: batch.ids.len() as u32,
        expires_at: batch.expires_at.to_rfc3339(),
    }))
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
pub async fn change_accounts<B: Batches>(
    State((batches, waiting)): State<(B, WakeAccount)>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<BatchCommand>,
) -> Result<Json<Vec<BatchResult>>> {
    actor.require("batch")?;
    let cmd = authenticated(&actor, &headers, None, &body)?;
    let applied = application::catalog::apply_schedule(
        &batches,
        &waiting,
        cmd,
        id(&body.revision)?,
        id(&body.snapshot)?,
        body.changes.decode()?.scheduling()?,
    )
    .await?;
    Ok(Json(
        applied
            .into_iter()
            .map(|(id, revision)| BatchResult {
                id: id.to_string(),
                revision: Some(revision.to_string()),
                status: "applied".into(),
                code: None,
            })
            .collect(),
    ))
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

pub fn routes<C, E, M, B>(
    catalog: C,
    edit: E,
    availability: M,
    discovery: Capabilities,
    batches: B,
    wake: WakeAccount,
) -> Router
where
    C: Read,
    E: Edit,
    M: Availability,
    B: Batches,
{
    Router::new()
        .route("/capabilities", get(capabilities).with_state(discovery))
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
                axum::routing::patch(update_account::<C, E>).with_state((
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
            post(change_accounts::<B>).with_state((batches, wake)),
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
