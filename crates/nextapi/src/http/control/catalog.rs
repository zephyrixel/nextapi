use super::CapabilityQuery;
use super::ListQuery;
use crate::http::common::*;
use crate::http::dto::*;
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

pub(crate) fn meter(operation: &str) -> (ledger::Dimension, &'static str, &'static str) {
    use ledger::Dimension::*;
    match operation {
        "images" => (ImageCount, "images", "image"),
        "cachedContents" => (CacheStorage, "cache_storage", "token_second"),
        "web_search" | "alpha_search" | "x_search" | "proxy_search" => {
            (SearchSuccess, "search_success", "request")
        }
        "tts" => (Speech, "speech", "character"),
        "stt" => (Audio, "audio", "millisecond"),
        "realtime" => (RealtimeAudio, "realtime_audio", "millisecond"),
        "video" => (VideoDuration, "video", "millisecond"),
        _ => (TotalTokens, "total_tokens", "token"),
    }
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
    State(app): State<Services>,
    User(actor): User,
    Query(query): Query<CapabilityQuery>,
) -> Result<Response> {
    let operation = query.operation.as_deref().unwrap_or("chat");
    let profiles = profiles(operation)?;
    let (dimension, name, unit) = meter(operation);
    let groups = match query.group_id {
        Some(group) if actor.groups.contains(&id(&group)?) => vec![id(&group)?],
        Some(_) => return Err(ErrorCode::Forbidden),
        None => actor.groups,
    };
    let models = app.store.models(actor.id, &groups, dimension).await?;
    let strings = |values: &[&str]| values.iter().map(|s| (*s).to_owned()).collect();
    let mut entries = Vec::new();
    for row in models {
        let Some(route) = app.deployment.discover(&row, operation, false) else {
            continue;
        };
        let billable = row.billable;
        let limit = route.limit().to_string();
        for profile in profiles {
            let value = match name {
                "images" | "search_success" => "1".to_owned(),
                "cache_storage" => u32::MAX.to_string(),
                "speech" => "10000".to_owned(),
                "audio" => "600000".to_owned(),
                "realtime_audio" => "120000".to_owned(),
                "video" => "15000".to_owned(),
                _ => limit.clone(),
            };
            entries.push(Capability {
                default_alias: (row.is_fallback && row.billable).then(|| "default".to_owned()),
                platform: row.platform.clone(),
                access_mode: if let Some(config) = app.integrations() {
                    if config.oauth.values().any(|p| {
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
                    dimension: name.into(),
                    unit: unit.into(),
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
    State(app): State<Services>,
    Admin(_): Admin,
) -> Result<Json<Page<GroupView>>> {
    Ok(page(app.store.groups(None).await?.into_iter().map(group)))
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
    State(app): State<Services>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<GroupCreate>,
) -> Result<(StatusCode, Json<GroupView>)> {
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
                || !app.integrations().is_some_and(|c| {
                    c.oauth.values().any(|p| {
                        p.upstream() == Some(platform.as_str()) && p.models().contains_key(name)
                    })
                })
        })
    {
        return Err(ErrorCode::Unsatisfied);
    }
    if let Some(config) = app.integrations()
        && !config.oauth.values().any(|client| {
            client.upstream().is_some() && client.upstream() == body.platform.as_deref()
        })
    {
        return Err(ErrorCode::Unsatisfied);
    }
    let cmd = command(actor.id, &headers, "create_group", None, &body)?;
    let id = app
        .store
        .create_group(
            cmd,
            NewGroup {
                name: text(body.name)?,
                platform: body.platform.unwrap_or_else(|| "simulated".into()),
                models: body.models.into_iter().map(text).collect::<Result<_>>()?,
                members: ids(&body.member_ids)?,
                mixed: body.mixed,
                adapters: body.adapters,
                display_upstream: body.display_upstream,
            },
            actor.revision,
        )
        .await?;
    let row = app
        .store
        .groups(Some(id))
        .await?
        .pop()
        .ok_or(ErrorCode::NotFound)?;
    Ok((StatusCode::CREATED, Json(group(row))))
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
    State(app): State<Services>,
    Admin(_): Admin,
) -> Result<Json<Page<AccountView>>> {
    Ok(page(
        app.store.accounts(None).await?.into_iter().map(account),
    ))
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
    State(app): State<Services>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<AccountCreate>,
) -> Result<(StatusCode, Json<AccountView>)> {
    let supported = match body.access_mode.as_str() {
        "local" => {
            app.integrations().is_none()
                && matches!(body.platform.as_str(), "simulated" | "compatible")
        }
        "oauth" | "direct" => app.integrations().is_some_and(|i| {
            i.oauth.values().any(|p| {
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
    let cmd = command(actor.id, &headers, "create_account", None, &body)?;
    let change = Change {
        direct: body.access_mode == "direct",
        platform: Some(body.platform),
        name: Some(text(body.name)?),
        enabled: Some(body.enabled),
        capacity: Some(capacity(body.capacity)?),
        groups: Some(ids(&body.group_ids)?),
        cost: Some(multiplier(&body.cost_multiplier)?),
    };
    let id = app.store.save_account(cmd, None, change).await?;
    Ok((StatusCode::CREATED, Json(read(&app, id).await?)))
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
    State(app): State<Services>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<AccountPatch>,
) -> Result<Response> {
    if body.proxy_id.is_some() {
        return Err(ErrorCode::Unsatisfied);
    }
    let cmd = command(actor.id, &headers, "update_account", Some(id), &body)?;
    let change = Change {
        direct: false,
        platform: None,
        name: body.name.map(text).transpose()?,
        enabled: body.enabled,
        capacity: body.capacity.map(capacity).transpose()?,
        groups: body.group_ids.as_deref().map(ids).transpose()?,
        cost: body
            .cost_multiplier
            .as_deref()
            .map(multiplier)
            .transpose()?,
    };
    app.store
        .save_account(cmd, Some(revision(&headers)?), change)
        .await?;
    let view = read(&app, id).await?;
    app.waiting.wake(id).await;
    Ok(tagged(&view.revision, &view))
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
    State(app): State<Services>,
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
    let mut ids = Vec::new();
    let mut revisions = Vec::new();
    for item in items {
        ids.push(id(&item.id)?);
        revisions.push(id(&item.revision)?);
    }
    let batch = app
        .store
        .preview_schedule(&actor, &ids, &revisions, scheduling(body.changes)?)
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
    State(app): State<Services>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<BatchCommand>,
) -> Result<Json<Vec<BatchResult>>> {
    actor.require("batch")?;
    let rev = id(&body.revision)?;
    if actor.revision != rev {
        return Err(ErrorCode::RevisionMismatch);
    }
    let cmd = command(actor.id, &headers, "batch", None, &body)?;
    let batch = app
        .store
        .schedule(cmd, id(&body.snapshot)?, rev, scheduling(body.changes)?)
        .await?;
    let mut results = Vec::new();
    for (id, revision) in batch.ids.into_iter().zip(batch.revisions) {
        app.waiting.wake(id).await;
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
pub(crate) fn group(row: Group) -> GroupView {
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
async fn read(app: &Services, id: i64) -> Result<AccountView> {
    app.store
        .accounts(Some(id))
        .await?
        .pop()
        .map(account)
        .ok_or(ErrorCode::NotFound)
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}",operation_id="getAccount",params(("id"=String,Path)),
 responses((status=200,body=AccountView),(status="default",body=ErrorEnvelope)))]
pub async fn get_account(
    State(app): State<Services>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Response> {
    let view = read(&app, id).await?;
    Ok(tagged(&view.revision, &view))
}
