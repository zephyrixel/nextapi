use super::ListQuery;
use crate::http::common::*;
use crate::http::dto::*;
use storage::pg::identity::{Actor, Grant, GrantChange, Permissions};

#[utoipa::path(
    get, path = "/api/v2/public/site", operation_id = "publicSite",
    responses(
        (status = 200, body = Site, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn public_site(State(app): State<Services>) -> Result<Response> {
    let row = app.store.settings("site", None).await?;
    let rev = row.revision.to_string();
    Ok(tagged(
        &rev,
        Site {
            title: row.title.ok_or(ErrorCode::Unavailable)?,
            registration_open: false,
            supported_locales: vec!["zh".into(), "en".into()],
            revision: rev.clone(),
        },
    ))
}

#[utoipa::path(
    get, path = "/api/v2/me", operation_id = "currentUser",
    responses(
        (status = 200, body = Me, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn current_user(User(actor): User) -> Response {
    tagged(&actor.revision.to_string(), me(actor))
}

#[utoipa::path(
    post, path = "/api/v2/sessions", operation_id = "createSession",
    request_body = SessionRequest,
    responses(
        (status = 201, body = SessionResult),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_session(
    State(app): State<Services>,
    Json(input): Json<SessionRequest>,
) -> Result<Response> {
    if input.name.trim().is_empty()
        || input.name.len() > 96
        || !(12..=256).contains(&input.password.len())
    {
        return Err(ErrorCode::Unauthenticated);
    }
    let _permit = app
        .login_budget
        .try_acquire()
        .map_err(|_| ErrorCode::RateLimited)?;
    let (user, revision, verifier) = app.store.login(&input.name).await?;
    if !tokio::task::spawn_blocking(move || crate::bootstrap::verify(&input.password, &verifier))
        .await
        .map_err(|_| ErrorCode::Unavailable)?
    {
        return Err(ErrorCode::Unauthenticated);
    }
    issue(&app, user, revision, None).await
}

#[utoipa::path(
    post, path = "/api/v2/sessions/refresh", operation_id = "refreshSession",
    responses(
        (status = 200, body = SessionResult),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn refresh_session(
    State(app): State<Services>,
    User(actor): User,
    headers: HeaderMap,
) -> Result<Response> {
    issue(
        &app,
        actor.id,
        actor.revision,
        Some(session_digest(&headers)?),
    )
    .await
}

#[utoipa::path(
    delete, path = "/api/v2/sessions/current", operation_id = "endSession",
    responses(
        (status = 204),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn end_session(
    State(app): State<Services>,
    User(_): User,
    headers: HeaderMap,
) -> Result<Response> {
    app.store.logout(&session_digest(&headers)?).await?;
    Ok((
        StatusCode::NO_CONTENT,
        [("set-cookie", cookie("", 0, &app.origin))],
    )
        .into_response())
}

#[utoipa::path(
    get, path = "/api/v2/keys", operation_id = "listKeys",
    params(ListQuery),
    responses(
        (status = 200, body = Page<KeyView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_keys(
    State(app): State<Services>,
    User(actor): User,
) -> Result<Json<Page<KeyView>>> {
    Ok(page(
        app.store.keys(actor.id, None).await?.into_iter().map(view),
    ))
}

#[utoipa::path(
    post, path = "/api/v2/keys", operation_id = "createKey",
    params(("Idempotency-Key" = String, Header)),
    request_body = KeyCreate,
    responses(
        (status = 201, body = KeyCreated),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_key(
    State(app): State<Services>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<KeyCreate>,
) -> Result<(StatusCode, Json<KeyCreated>)> {
    if !body.address_policy.is_empty() {
        return Err(ErrorCode::Unsatisfied);
    }
    let cmd = command(actor.id, &headers, "create_key", None, &body)?;
    let group = member(&actor, &body.group_ids)?;
    let expiry = body.expires_at.as_deref().map(instant).transpose()?;
    let delivery = random_value();
    let (id, fresh) = app
        .store
        .create_key(
            cmd,
            text(body.label)?,
            group,
            expiry,
            body.quota.map(amount).transpose()?,
            &digest(&delivery),
        )
        .await?;
    let identity = read(&app, actor.id, id).await?;
    Ok((
        StatusCode::CREATED,
        Json(KeyCreated {
            identity,
            delivery: fresh.then_some(delivery),
        }),
    ))
}

#[utoipa::path(
    get, path = "/api/v2/keys/{id}", operation_id = "getKey",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = KeyView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_key(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Response> {
    let key = read(&app, actor.id, id).await?;
    Ok(tagged(&key.revision, &key))
}

#[utoipa::path(
    patch, path = "/api/v2/keys/{id}", operation_id = "updateKey",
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
pub async fn update_key(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<KeyPatch>,
) -> Result<Response> {
    if body.address_policy.is_some() {
        return Err(ErrorCode::Unsatisfied);
    }
    let cmd = command(actor.id, &headers, "update_key", Some(id), &body)?;
    let group = body
        .group_ids
        .as_ref()
        .map(|v| member(&actor, v))
        .transpose()?;
    let expiry = match body.expires_at {
        None => None,
        Some(NullableEdit::Clear {}) => Some(None),
        Some(NullableEdit::Set { value }) => Some(Some(instant(&value)?)),
    };
    let quota = match body.quota {
        None => None,
        Some(NullableEdit::Clear {}) => Some(None),
        Some(NullableEdit::Set { value }) => Some(Some(amount(value)?)),
    };
    let change = GrantChange {
        quota,
        label: body.label.map(text).transpose()?,
        active: body.active,
        group,
        expiry,
        revoke: false,
    };
    app.store
        .change_key(cmd, revision(&headers)?, change)
        .await?;
    let key = read(&app, actor.id, id).await?;
    Ok(tagged(&key.revision, &key))
}

#[utoipa::path(
    delete, path = "/api/v2/keys/{id}", operation_id = "revokeKey",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header), ("If-Match" = String, Header)),
    responses(
        (status = 204),
        (status = 412, body = ErrorEnvelope),
        (status = 428, body = ErrorEnvelope),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn revoke_key(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    let cmd = command(actor.id, &headers, "revoke_key", Some(id), &())?;
    let change = GrantChange {
        label: None,
        active: Some(false),
        group: None,
        expiry: None,
        quota: None,
        revoke: true,
    };
    app.store
        .change_key(cmd, revision(&headers)?, change)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn me(actor: Actor) -> Me {
    Me {
        id: actor.id.to_string(),
        display_name: actor.name,
        groups: actor.groups.iter().map(i64::to_string).collect(),
        delegated_actions: actor.scopes,
        setting_sections: actor.setting_sections,
        reconciliation_owner_ids: actor
            .reconciliation_owners
            .iter()
            .map(i64::to_string)
            .collect(),
        order_instance_ids: actor.order_instances.iter().map(i64::to_string).collect(),
        review_group_ids: actor.review_groups.iter().map(i64::to_string).collect(),
        batch_group_ids: actor.batch_groups.iter().map(i64::to_string).collect(),
        actions: access::console::actions(actor.admin)
            .into_iter()
            .map(Action::from)
            .collect(),
        authority_revision: actor.revision.to_string(),
    }
}
fn cookie(value: &str, age: u32, origin: &str) -> String {
    let secure = if origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    format!("session={value}; HttpOnly; SameSite=Strict; Path=/api/v2; Max-Age={age}{secure}")
}
pub(crate) async fn issue(
    app: &Services,
    user: i64,
    revision: i64,
    old: Option<Vec<u8>>,
) -> Result<Response> {
    let value = random_value();
    let actor = app
        .store
        .issue(user, revision, &digest(&value), old.as_deref())
        .await?;
    let status = if old.is_some() {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((
        status,
        [("set-cookie", cookie(&value, 28800, &app.origin))],
        Json(SessionResult::Authenticated {
            user: Box::new(me(actor)),
        }),
    )
        .into_response())
}
fn member(actor: &Actor, groups: &[String]) -> Result<i64> {
    let [group] = groups else {
        return Err(ErrorCode::Unsatisfied);
    };
    let group = id(group)?;
    if !actor.groups.contains(&group) {
        return Err(ErrorCode::Forbidden);
    }
    Ok(group)
}
fn view(key: Grant) -> KeyView {
    KeyView {
        id: key.id.to_string(),
        label: key.label,
        group_ids: vec![key.group_id.to_string()],
        expires_at: key.expires_at.map(|t| t.to_rfc3339()),
        address_policy: vec![],
        quota: key.quota.map(money),
        active: key.active,
        revision: key.revision.to_string(),
    }
}
async fn read(app: &Services, user: i64, id: i64) -> Result<KeyView> {
    app.store
        .keys(user, Some(id))
        .await?
        .pop()
        .map(view)
        .ok_or(ErrorCode::NotFound)
}

#[utoipa::path(put,path="/api/v2/admin/users/{id}/permissions",operation_id="setPermissions",
 params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),
 request_body=Delegation,responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn set_permissions(
    State(app): State<Services>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<Delegation>,
) -> Result<Json<Reference>> {
    let expected = revision(&headers)?;
    let next = expected.checked_add(1).ok_or(ErrorCode::InvalidInput)?;
    let cmd = command(actor.id, &headers, "delegate", Some(id), &(id, &body))?;
    app.store
        .delegate(
            cmd,
            actor.revision,
            id,
            expected,
            Permissions {
                scopes: body.actions,
                setting_sections: body.setting_sections,
                batch_groups: ids(&body.batch_group_ids)?,
                reconciliation_owners: ids(&body.reconciliation_owner_ids)?,
                order_instances: ids(&body.order_instance_ids)?,
                review_groups: ids(&body.review_group_ids)?,
            },
        )
        .await?;
    Ok(Json(Reference {
        id: id.to_string(),
        revision: next.to_string(),
    }))
}
