use super::ListQuery;
use crate::http::common::*;
use crate::http::dto::*;
use access::Actor;
use storage::pg::identity::{Grant, GrantChange, NewGrant, Permissions};

crate::substate! {
    Issuer {
        identity: storage::PgIdentity,
        members: storage::PgMembers,
        integrations: crate::integrations::Configured,
        origin: String,
    }
}
#[utoipa::path(
    get, path = "/api/v2/public/site", operation_id = "publicSite",
    responses(
        (status = 200, body = Site, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn public_site(
    State(control): State<storage::PgControl>,
    State(integrations): State<crate::integrations::Configured>,
) -> Result<Response> {
    let row = control.settings("site", None).await?;
    let rev = row.revision.to_string();
    Ok(tagged(
        &rev,
        Site {
            title: row.title.ok_or(ErrorCode::Unavailable)?,
            registration_open: !integrations
                .as_ref()
                .is_some_and(|c| c.publication.admin_only)
                && integrations
                    .as_ref()
                    .and_then(|i| i.email.as_ref())
                    .is_some_and(|m| m.config.registration_open),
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
    State(factors): State<storage::PgFactors>,
    State(outbox): State<super::accounts::Outbox>,
    State(issuer): State<Issuer>,
    State(login_budget): State<crate::composition::LoginBudget>,
    State(waiting): State<std::sync::Arc<storage::RedisWaitRoom>>,
    headers: HeaderMap,
    Json(input): Json<SessionRequest>,
) -> Result<Response> {
    if let Some(cfg) = outbox.integrations.as_ref() {
        cfg.publication.check(input.terms_revision.as_deref())?
    }
    if input.name.trim().is_empty()
        || input.name.len() > 96
        || !(12..=256).contains(&input.password.len())
    {
        return Err(ErrorCode::Unauthenticated);
    }
    let permit = login_budget
        .0
        .clone()
        .try_acquire_owned()
        .map_err(|_| ErrorCode::RateLimited)?;
    let mailer = outbox.integrations.as_ref().and_then(|i| i.email.as_ref());
    let login = match issuer.identity.login(&input.name).await {
        Err(storage::StorageError::Authentication)
            if mailer.is_some() && input.name.contains('@') =>
        {
            let canonical = mailer
                .and_then(|m| m.address(&input.name))
                .ok_or(ErrorCode::Unauthenticated)?;
            issuer.identity.login(&canonical).await?
        }
        result => result?,
    };
    waiting.throttle_subject("login", login.id, 20).await?;
    if !tokio::task::spawn_blocking(move || {
        let _permit = permit;
        crate::bootstrap::verify(&input.password, &login.verifier)
    })
    .await
    .map_err(|_| ErrorCode::Unavailable)?
    {
        return Err(ErrorCode::Unauthenticated);
    }
    if let Some(revision) = input.terms_revision.as_deref() {
        issuer.members.login_consent(login.id, revision).await?;
    }
    if let Some(response) = super::factors::challenge(
        &factors,
        &outbox.origin,
        login.id,
        login.password_generation,
        false,
    )
    .await?
    {
        return Ok(response);
    }
    if mailer.is_some_and(|m| m.config.confirm_login)
        && let Some(address) = login.verified_email
    {
        let flow_id = random_value();
        super::accounts::queue(
            &outbox,
            "login",
            &address,
            Some(login.password_generation),
            &flow_id,
            super::templates::language(&headers),
        )
        .await?;
        return Ok((StatusCode::CREATED, Json(SessionResult::Verify { flow_id })).into_response());
    }
    issue(
        &issuer,
        login.id,
        login.revision,
        None,
        Some(login.password_generation),
    )
    .await
}

#[utoipa::path(
    post, path = "/api/v2/sessions/refresh", operation_id = "refreshSession",
    responses(
        (status = 200, body = SessionResult),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn refresh_session(
    State(issuer): State<Issuer>,
    User(actor): User,
    headers: HeaderMap,
) -> Result<Response> {
    issue(
        &issuer,
        actor.id,
        actor.revision,
        Some(session_digest(&headers)?),
        Some(actor.password_generation),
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
    State(identity): State<storage::PgIdentity>,
    State(site_origin): State<String>,
    User(_): User,
    headers: HeaderMap,
) -> Result<Response> {
    identity.logout(&session_digest(&headers)?).await?;
    Ok((
        StatusCode::NO_CONTENT,
        [("set-cookie", cookie("", 0, &site_origin))],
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
    State(identity): State<storage::PgIdentity>,
    User(actor): User,
) -> Result<Json<Page<KeyView>>> {
    Ok(Json(key_page(&identity, actor.id).await?))
}

pub(crate) async fn key_page(identity: &storage::PgIdentity, user: i64) -> Result<Page<KeyView>> {
    Ok(identity
        .keys(user, None)
        .await?
        .into_iter()
        .map(view)
        .collect())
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
    State(identity): State<storage::PgIdentity>,
    State(routing): State<storage::PgRouting>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<KeyCreate>,
) -> Result<(StatusCode, Json<KeyCreated>)> {
    Ok((
        StatusCode::CREATED,
        Json(
            issue_key(
                &identity,
                &routing,
                WriteRequest::console(&actor, &headers),
                body,
            )
            .await?,
        ),
    ))
}

pub(crate) async fn issue_key(
    identity: &storage::PgIdentity,
    routing: &storage::PgRouting,
    write: WriteRequest<'_>,
    body: KeyCreate,
) -> Result<KeyCreated> {
    let actor = write.actor;
    let cmd = write.command("create_key", None, &body)?;
    let group = if body.group_ids.is_empty() {
        routing.default_group(actor.id).await?
    } else {
        member(actor, &body.group_ids)?
    };
    let expiry = body.expires_at.as_deref().map(instant).transpose()?;
    let delivery = random_value();
    let (id, fresh) = identity
        .create_key(
            cmd,
            NewGrant {
                label: text(body.label)?,
                group,
                expiry,
                quota: body.quota.map(amount).transpose()?,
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
    get, path = "/api/v2/keys/{id}", operation_id = "getKey",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = KeyView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_key(
    State(identity): State<storage::PgIdentity>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Response> {
    let key = read(&identity, actor.id, id).await?;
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
    State(identity): State<storage::PgIdentity>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<KeyPatch>,
) -> Result<Response> {
    let view = edit_key(&identity, WriteRequest::console(&actor, &headers), id, body).await?;
    Ok(tagged(&view.revision, &view))
}

pub(crate) async fn edit_key(
    identity: &storage::PgIdentity,
    write: WriteRequest<'_>,
    id: i64,
    body: KeyPatch,
) -> Result<KeyView> {
    let actor = write.actor;
    let expected = write.revision()?;
    let cmd = write.command("update_key", Some(id), &body)?;
    let group = body
        .group_ids
        .as_ref()
        .map(|v| member(actor, v))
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
        address_policy: body.address_policy.map(networks).transpose()?,
        quota,
        label: body.label.map(text).transpose()?,
        active: body.active,
        group,
        expiry,
        revoke: false,
    };
    identity.change_key(cmd, expected, change).await?;
    let key = read(identity, actor.id, id).await?;
    Ok(key)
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
    State(identity): State<storage::PgIdentity>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    remove_key(&identity, WriteRequest::console(&actor, &headers), id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn remove_key(
    identity: &storage::PgIdentity,
    write: WriteRequest<'_>,
    id: i64,
) -> Result<()> {
    let expected = write.revision()?;
    let cmd = write.command("revoke_key", Some(id), &())?;
    let change = GrantChange {
        address_policy: None,
        label: None,
        active: Some(false),
        group: None,
        expiry: None,
        quota: None,
        revoke: true,
    };
    identity.change_key(cmd, expected, change).await?;
    Ok(())
}

pub(crate) fn me(actor: Actor) -> Me {
    Me {
        avatar: actor.avatar,
        id: actor.id.to_string(),
        display_name: actor.display_name.unwrap_or(actor.name),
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
    issuer: &Issuer,
    user: i64,
    revision: i64,
    old: Option<Vec<u8>>,
    generation: Option<i64>,
) -> Result<Response> {
    if issuer
        .integrations
        .as_ref()
        .is_some_and(|c| c.publication.admin_only)
        && !issuer.members.is_admin(user.try_into()?).await?
    {
        return Err(ErrorCode::Forbidden);
    }
    let value = random_value();
    let actor = issuer
        .identity
        .issue(user, revision, &digest(&value), old.as_deref(), generation)
        .await?;
    let status = if old.is_some() {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((
        status,
        [("set-cookie", cookie(&value, 28800, &issuer.origin))],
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
fn networks(entries: Vec<String>) -> Result<Vec<String>> {
    use ipnet::IpNet;
    if entries.len() > 64 {
        return Err(ErrorCode::InvalidInput);
    }
    entries
        .into_iter()
        .map(|raw| {
            let net = raw
                .parse::<IpNet>()
                .or_else(|_| raw.parse::<std::net::IpAddr>().map(IpNet::from))
                .map_err(|_| ErrorCode::InvalidInput)?;
            // Never silently broaden a host address to the containing subnet.
            if net != net.trunc() || net.addr() != net.addr().to_canonical() {
                return Err(ErrorCode::InvalidInput);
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
        quota: key.quota.map(money),
        active: key.active,
        revision: key.revision.to_string(),
    }
}
pub(crate) async fn read(identity: &storage::PgIdentity, user: i64, id: i64) -> Result<KeyView> {
    identity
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
    State(delegations): State<storage::PgDelegations>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<Delegation>,
) -> Result<Json<Reference>> {
    let expected = revision(&headers)?;
    let next = expected.checked_add(1).ok_or(ErrorCode::InvalidInput)?;
    let cmd = command(&actor, &headers, "delegate", Some(id), &(id, &body))?;
    delegations
        .delegate(
            cmd,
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
