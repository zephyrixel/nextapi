use super::CapabilityQuery;
use super::ListQuery;
use crate::http::common::*;
use crate::http::dto::*;
use gateway::invoke::Route as _;
use storage::pg::catalog::{Account, Change, Group, NewGroup};
use storage::pg::control::Scheduling;

// Keep the protocol and transport paired. Advertising one combined list
// would incorrectly promise Messages over WS and Live over HTTP.
#[derive(serde::Serialize)]
pub(crate) struct InputProfile {
    pub transports: &'static [&'static str],
    required: &'static [&'static str],
    pub optional: &'static [&'static str],
}

pub(crate) fn profiles(operation: &str) -> Result<&'static [InputProfile]> {
    const HTTP: &[&str] = &["json", "sse"];
    Ok(match operation {
        "systemone" => &[InputProfile {
            transports: &["json"],
            required: &["model", "state", "questions"],
            optional: &[],
        }],
        "interactions" => &[InputProfile {
            transports: &["json"],
            required: &["model", "input"],
            optional: &["previous_interaction_id", "system_instruction"],
        }],
        "cachedContents" => &[InputProfile {
            transports: &["json"],
            required: &["model", "contents"],
            optional: &["ttl", "displayName", "systemInstruction"],
        }],
        "web_search" | "x_search" => &[InputProfile {
            transports: &["json"],
            required: &["model", "query"],
            optional: &["max_results"],
        }],
        "proxy_search" => &[InputProfile {
            transports: &["json"],
            required: &["model", "query", "connector"],
            optional: &["max_results"],
        }],
        "alpha_search" => &[InputProfile {
            transports: &["json"],
            required: &["model", "input"],
            optional: &["query"],
        }],
        "tts" => &[InputProfile {
            transports: &["json"],
            required: &["model", "text", "voice_id"],
            optional: &["language"],
        }],
        "stt" => &[InputProfile {
            transports: &["multipart"],
            required: &["model", "file"],
            optional: &["language"],
        }],
        "video" => &[InputProfile {
            transports: &["json"],
            required: &["model", "prompt", "duration"],
            optional: &[],
        }],
        "realtime" => &[InputProfile {
            transports: &["ws"],
            required: &["model"],
            optional: &[],
        }],
        "embeddings" => &[InputProfile {
            transports: &["json"],
            required: &["model", "input"],
            optional: &["encoding_format", "dimensions"],
        }],
        "generateContent" => &[InputProfile {
            transports: HTTP,
            required: &["contents"],
            optional: &["generationConfig.maxOutputTokens"],
        }],
        "chat" => &[InputProfile {
            transports: HTTP,
            required: &["model", "messages"],
            optional: &["stream", "max_tokens", "max_completion_tokens", "tools"],
        }],
        "responses" => &[
            InputProfile {
                transports: HTTP,
                required: &["model", "input"],
                optional: &[
                    "stream",
                    "instructions",
                    "max_output_tokens",
                    "tools",
                    "reasoning",
                    "previous_response_id",
                    "retain_history",
                ],
            },
            InputProfile {
                transports: &["ws"],
                required: &["type", "event_id", "response"],
                optional: &["response.tools"],
            },
        ],
        "messages" => &[InputProfile {
            transports: HTTP,
            required: &["model", "messages", "max_tokens"],
            optional: &[
                "stream",
                "system",
                "tools",
                "thinking",
                "previous_message_id",
                "retain_history",
                "cache_control",
            ],
        }],
        "live" => &[InputProfile {
            transports: &["ws"],
            required: &["setup.model", "requestId", "clientContent"],
            optional: &["setup.tools"],
        }],
        "images" => &[InputProfile {
            transports: &["json"],
            required: &["model", "prompt"],
            optional: &[],
        }],
        _ => return Err(ErrorCode::Unsatisfied),
    })
}

#[utoipa::path(
    get, path = "/api/v2/capabilities", operation_id = "capabilities",
    params(CapabilityQuery),
    responses(
        (status = 200, body = CapabilityCatalog, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn capabilities(
    State(catalog): State<storage::PgCatalog>,
    State(model_routes): State<crate::routing::ModelRoutes>,
    User(actor): User,
    Query(query): Query<CapabilityQuery>,
) -> Result<Response> {
    let operation = query.operation.as_deref().unwrap_or("chat");
    let profiles = profiles(operation)?;
    let op = ::inference::CallOperation::named(operation).ok_or(ErrorCode::Unsatisfied)?;
    let meter = gateway::meter::spec(op);
    let groups = match query.group_id {
        Some(group) if actor.groups.contains(&id(&group)?) => vec![id(&group)?],
        Some(_) => return Err(ErrorCode::Forbidden),
        None => actor.groups,
    };
    let models = catalog.models(actor.id, &groups, meter).await?;
    let strings = |values: &[&str]| values.iter().map(|s| (*s).to_owned()).collect();
    let mut entries = Vec::new();
    for row in models {
        let Some(route) = model_routes.discover(&row, operation, false) else {
            continue;
        };
        let billable = row.billable;
        for profile in profiles {
            let value = op.limit(route.limit()).to_string();
            entries.push(Capability {
                default_alias: (row.is_fallback && row.billable).then(|| "default".to_owned()),
                platform: row.platform.clone(),
                access_mode: if let Some(config) = model_routes.providers() {
                    if config.values().any(|p| {
                        p.upstream() == Some(&row.platform)
                            && p.direct()
                            && p.models().contains_key(&row.model)
                    }) {
                        "direct"
                    } else {
                        "oauth"
                    }
                } else {
                    "local"
                }
                .into(),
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
        serde_json::to_vec(&entries).map_err(|_| ErrorCode::Unavailable)?,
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
    get, path = "/api/v2/admin/groups", operation_id = "listGroups",
    params(ListQuery),
    responses(
        (status = 200, body = Page<GroupView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_groups(
    State(catalog): State<storage::PgCatalog>,
    Admin(_): Admin,
) -> Result<Json<Page<GroupView>>> {
    Ok(Json(group_page(&catalog).await?))
}

pub(crate) async fn group_page(catalog: &storage::PgCatalog) -> Result<Page<GroupView>> {
    Ok(catalog.groups(None).await?.into_iter().map(group).collect())
}

#[utoipa::path(
    post, path = "/api/v2/admin/groups", operation_id = "createGroup",
    params(("Idempotency-Key" = String, Header)),
    request_body = GroupCreate,
    responses(
        (status = 201, body = GroupView),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_group(
    State(catalog): State<storage::PgCatalog>,
    State(admin): State<storage::PgCatalogAdmin>,
    State(model_routes): State<crate::routing::ModelRoutes>,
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

pub(crate) async fn add_group(
    catalog: &storage::PgCatalog,
    admin: &storage::PgCatalogAdmin,
    model_routes: &crate::routing::ModelRoutes,
    write: WriteRequest<'_>,
    body: GroupCreate,
) -> Result<GroupView> {
    if (!body.mixed && !body.adapters.is_empty())
        || body.models.is_empty()
        || body.member_ids.is_empty()
        || body
            .display_upstream
            .iter()
            .any(|m| !body.models.contains(m))
        || body.adapters.iter().any(|(name, platform)| {
            !body.models.contains(name)
                || !matches!(
                    (body.platform.as_deref(), platform.as_str()),
                    (Some("claude"), "antigravity" | "bedrock") | (Some("gemini"), "antigravity")
                )
                || model_routes.model(platform, name).is_none()
        })
    {
        return Err(ErrorCode::Unsatisfied);
    }
    if let Some(config) = model_routes.providers()
        && !config.values().any(|client| {
            client.upstream().is_some() && client.upstream() == body.platform.as_deref()
        })
    {
        return Err(ErrorCode::Unsatisfied);
    }
    let cmd = write.command("create_group", None, &body)?;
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

pub(crate) async fn group_view(
    catalog: &storage::PgCatalog,
    id: core_types::GroupId,
) -> Result<GroupView> {
    catalog
        .groups(Some(id))
        .await?
        .pop()
        .map(group)
        .ok_or(ErrorCode::NotFound)
}

#[utoipa::path(
    get, path = "/api/v2/admin/accounts", operation_id = "listAccounts",
    params(ListQuery),
    responses(
        (status = 200, body = Page<AccountView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_accounts(
    State(catalog): State<storage::PgCatalog>,
    Admin(_): Admin,
) -> Result<Json<Page<AccountView>>> {
    Ok(Json(account_page(&catalog).await?))
}

pub(crate) async fn account_page(catalog: &storage::PgCatalog) -> Result<Page<AccountView>> {
    Ok(catalog
        .accounts(None)
        .await?
        .into_iter()
        .map(account)
        .collect())
}

#[utoipa::path(
    post, path = "/api/v2/admin/accounts", operation_id = "createAccount",
    params(("Idempotency-Key" = String, Header)),
    request_body = AccountCreate,
    responses(
        (status = 201, body = AccountView),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_account(
    State(catalog): State<storage::PgCatalog>,
    State(admin): State<storage::PgCatalogAdmin>,
    State(model_routes): State<crate::routing::ModelRoutes>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<AccountCreate>,
) -> Result<(StatusCode, Json<AccountView>)> {
    let supported = match body.access_mode.as_str() {
        "local" => {
            model_routes.providers().is_none()
                && matches!(body.platform.as_str(), "simulated" | "compatible")
        }
        "oauth" | "direct" => model_routes.providers().is_some_and(|i| {
            i.values().any(|p| {
                p.upstream() == Some(&body.platform) && p.direct() == (body.access_mode == "direct")
            })
        }),
        _ => false,
    };
    if !supported
        || body.proxy_id.is_some()
        || body.parent_id.is_some()
        || body.group_ids.is_empty()
    {
        return Err(ErrorCode::Unsatisfied);
    }
    let cmd = command(&actor, &headers, "create_account", None, &body)?;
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
    patch, path = "/api/v2/admin/accounts/{id}", operation_id = "updateAccount",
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
pub async fn update_account(
    State(catalog): State<storage::PgCatalog>,
    State(admin): State<storage::PgCatalogAdmin>,
    State(waiting): State<std::sync::Arc<storage::RedisWaitRoom>>,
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

pub(crate) async fn edit_account(
    catalog: &storage::PgCatalog,
    admin: &storage::PgCatalogAdmin,
    waiting: &storage::RedisWaitRoom,
    write: WriteRequest<'_>,
    id: i64,
    body: AccountPatch,
) -> Result<AccountView> {
    if body.proxy_id.is_some() {
        return Err(ErrorCode::Unsatisfied);
    }
    let expected = write.revision()?;
    let cmd = write.command("update_account", Some(id), &body)?;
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
    let account = admin.save_account(cmd, Some(expected), change).await?;
    let view = account_view(catalog, account).await?;
    waiting.wake(account.get()).await;
    Ok(view)
}

#[utoipa::path(
    post, path = "/api/v2/admin/accounts/batch-preview", operation_id = "previewAccounts",
    request_body = BatchPreviewRequest,
    responses(
        (status = 200, body = BatchPreview),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn preview_accounts(
    State(batches): State<storage::PgAccountBatches>,
    User(actor): User,
    Json(body): Json<BatchPreviewRequest>,
) -> Result<Json<BatchPreview>> {
    actor.require("batch")?;
    let Selection::Explicit { items } = body.selection else {
        return Err(ErrorCode::Unsatisfied);
    };
    if !(1..=100).contains(&items.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let accounts = items
        .iter()
        .map(|item| Ok((typed_id(&item.id)?, id(&item.revision)?)))
        .collect::<Result<_>>()?;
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
        return Err(ErrorCode::Unsatisfied);
    }
    Ok(Scheduling {
        enabled: patch.enabled,
        ceiling: patch.capacity.map(capacity).transpose()?,
    })
}

#[utoipa::path(
    post, path = "/api/v2/admin/accounts/batches", operation_id = "changeAccounts",
    params(("Idempotency-Key" = String, Header)),
    request_body = BatchCommand,
    responses(
        (status = 200, body = Vec<BatchResult>),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn change_accounts(
    State(batches): State<storage::PgAccountBatches>,
    State(waiting): State<std::sync::Arc<storage::RedisWaitRoom>>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<BatchCommand>,
) -> Result<Json<Vec<BatchResult>>> {
    actor.require("batch")?;
    let rev = id(&body.revision)?;
    if actor.revision != rev {
        return Err(ErrorCode::RevisionMismatch);
    }
    let cmd = command(&actor, &headers, "batch", None, &body)?;
    let batch = batches
        .schedule(cmd, id(&body.snapshot)?, scheduling(body.changes)?)
        .await?;
    let mut results = Vec::new();
    for (id, revision) in batch.ids.into_iter().zip(batch.revisions) {
        waiting.wake(id).await;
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
    value.try_into().map_err(|_| ErrorCode::InvalidInput)
}
pub(super) fn multiplier(value: &str) -> Result<core_types::Amount> {
    ledger::charge::usd(value)
        .ok()
        .filter(|n| (0..=100_000_000).contains(&n.atoms()))
        .ok_or(ErrorCode::InvalidInput)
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
pub(crate) async fn account_view(
    catalog: &storage::PgCatalog,
    id: core_types::AccountId,
) -> Result<AccountView> {
    catalog
        .accounts(Some(id))
        .await?
        .pop()
        .map(account)
        .ok_or(ErrorCode::NotFound)
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}",operation_id="getAccount",params(("id"=String,Path)),
 responses((status=200,body=AccountView),(status="default",body=ErrorEnvelope)))]
pub async fn get_account(
    State(catalog): State<storage::PgCatalog>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Response> {
    let view = account_view(&catalog, id.try_into().map_err(|_| ErrorCode::NotFound)?).await?;
    Ok(tagged(&view.revision, &view))
}
