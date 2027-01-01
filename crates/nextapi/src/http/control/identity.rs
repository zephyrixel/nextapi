use super::ListQuery;
use crate::http::common::*;
use crate::http::dto::*;
use access::Actor;
use access::policy::Permissions;
use api::http::control::sessions;
use storage::pg::identity::{Grant, GrantChange, NewGrant};

#[derive(Clone)]
pub(crate) struct Issuer {
    pub(crate) identity: storage::PgIdentity,
    pub(crate) members: storage::PgMembers,
    pub(crate) integrations: crate::integrations::Configured,
    pub(crate) origin: String,
}
#[utoipa::path(
    get, path = "/api/v2/public/site", operation_id = "publicSite",
    responses(
        (status = 200, body = Site, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn public_site(
    State((control, integrations)): State<(storage::PgControl, crate::integrations::Configured)>,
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
    State((identity, routing)): State<(storage::PgIdentity, storage::PgRouting)>,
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
    let cmd = write.authenticated(None, &body)?;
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
    let cmd = write.authenticated(Some(id), &body)?;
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
    identity.change_key(cmd, id, expected, change).await?;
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

pub(crate) async fn issue(
    issuer: &Issuer,
    user: i64,
    revision: i64,
    old: Option<Vec<u8>>,
    generation: Option<i64>,
) -> Result<Response> {
    let status = if old.is_some() {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let (actor, value) = issue_session(
        issuer,
        access::session::SessionRequest {
            user,
            revision,
            generation,
            replace: old,
        },
    )
    .await?;
    Ok(sessions::authenticated(
        actor,
        &value,
        &issuer.origin,
        status,
    ))
}

async fn issue_session(
    issuer: &Issuer,
    request: access::session::SessionRequest,
) -> std::result::Result<(Actor, String), application::write::Failure> {
    runtime::identity::password::issue(
        &issuer.identity,
        &issuer.members,
        issuer
            .integrations
            .as_ref()
            .is_some_and(|c| c.publication.admin_only),
        request,
    )
    .await
}

#[derive(Clone)]
pub(crate) struct Sessions {
    pub(crate) login: runtime::identity::password::Login,
    pub(crate) outbox: super::accounts::Outbox,
    pub(crate) issuer: Issuer,
}

impl application::login::Sessions for Sessions {
    async fn password(
        &self,
        input: application::login::Password,
        locale: &'static str,
    ) -> std::result::Result<application::login::Outcome, application::write::Failure> {
        use application::login::Outcome;
        use runtime::identity::password::{Attempt, Outcome as Auth};
        let config = self.outbox.integrations.as_ref();
        if let Some(cfg) = config {
            cfg.publication.check(input.terms_revision.as_deref())?;
        }
        let mailer = config.and_then(|i| i.email.as_ref());
        let attempt = Attempt {
            name: input.name,
            password: input.password,
            terms_revision: input.terms_revision,
            confirm_email: mailer.is_some_and(|m| m.config.confirm_login),
        };
        Ok(
            match self
                .login
                .authenticate(attempt, |name| mailer.and_then(|m| m.address(name)))
                .await?
            {
                Auth::Factor { flow_id } => Outcome::Factor { flow_id },
                Auth::ConfirmEmail {
                    address,
                    generation,
                } => {
                    let flow_id = random_value();
                    self.outbox
                        .queue("login", &address, Some(generation), &flow_id, locale)
                        .await?;
                    Outcome::ConfirmEmail { flow_id }
                }
                Auth::Issue {
                    user,
                    revision,
                    generation,
                } => {
                    let (actor, value) = self
                        .issue(access::session::SessionRequest {
                            user,
                            revision,
                            generation: Some(generation),
                            replace: None,
                        })
                        .await?;
                    Outcome::Authenticated {
                        actor: Box::new(actor),
                        value,
                    }
                }
            },
        )
    }

    async fn issue(
        &self,
        request: access::session::SessionRequest,
    ) -> std::result::Result<(Actor, String), application::write::Failure> {
        issue_session(&self.issuer, request).await
    }

    async fn logout(
        &self,
        digest: Vec<u8>,
    ) -> std::result::Result<(), application::write::Failure> {
        Ok(self.issuer.identity.logout(&digest).await?)
    }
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
    let cmd = authenticated_write(&actor, &headers, Some(id), &(id, &body))?;
    delegations
        .delegate(
            cmd,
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
