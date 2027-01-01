//! One-time authorization flows and identity callbacks.
pub(crate) mod checks;
pub(super) mod options;
pub(crate) mod resets;
use super::{
    common::*,
    control::identity,
    dto::{ErrorCode, ErrorEnvelope},
};
use providers::oauth::Error;
use serde::{Deserialize, Serialize};
use storage::pg::oauth::Flow;
use utoipa::ToSchema;

crate::substate! {
    Providers {
        integrations: crate::integrations::Configured,
        oauth: storage::PgOAuth,
    }
}

crate::substate! {
    AccountLink {
        oauth: storage::PgOAuth,
        account_bindings: storage::PgAccountBindings,
        account_egress: storage::PgAccountEgress,
        proxy_routes: storage::ProxyRoutes,
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(tag = "purpose", rename_all = "snake_case", deny_unknown_fields)]
pub enum Start {
    Login { terms_revision: Option<String> },
    Register { terms_revision: Option<String> },
    Bind,
    Account { account_id: String },
}
#[derive(Serialize, ToSchema)]
pub struct AuthorizationLink {
    pub(super) url: String,
}
#[derive(Deserialize)]
pub struct Callback {
    pub(super) state: String,
    #[serde(alias = "authCode")]
    pub(super) code: Option<String>,
    pub(super) error: Option<String>,
}

impl From<Error> for ErrorCode {
    fn from(error: Error) -> Self {
        match error {
            Error::Invalid => Self::InvalidInput,
            Error::Revoked => Self::Unauthenticated,
            Error::Denied => Self::Forbidden,
            Error::Limited => Self::RateLimited,
            Error::Unavailable => Self::Unavailable,
        }
    }
}

#[utoipa::path(get,path="/api/v2/me/identities",operation_id="linkedIdentities",
    responses((status=200,body=[String]),(status="default",body=ErrorEnvelope)))]
pub async fn identities(
    State(Providers {
        integrations,
        oauth,
    }): State<Providers>,
    User(actor): User,
) -> Result<Json<Vec<String>>> {
    let Some(config) = integrations.as_ref() else {
        return Ok(Json(Vec::new()));
    };
    let linked = oauth.identity_issuers(actor.id).await?;
    Ok(Json(
        config
            .oauth
            .iter()
            .filter(|(_, provider)| {
                provider.upstream().is_none() && linked.contains(&provider.namespace())
            })
            .map(|(name, _)| name.clone())
            .collect(),
    ))
}

#[derive(Deserialize, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in=Query)]
pub struct Destination {
    return_to: Option<String>,
}

#[utoipa::path(post,path="/api/v2/oauth/{provider}/start",operation_id="startAuthorization",
    params(("provider"=String,Path),Destination),request_body=Start,
    responses((status=200,body=AuthorizationLink),(status="default",body=ErrorEnvelope)))]
pub async fn start(
    State(catalog_store): State<storage::PgCatalog>,
    State(identity): State<storage::PgIdentity>,
    State(Providers {
        integrations,
        oauth,
    }): State<Providers>,
    Path(name): Path<String>,
    headers: HeaderMap,
    Query(destination): Query<Destination>,
    Json(input): Json<Start>,
) -> Result<Response> {
    let config = integrations.as_ref().ok_or(ErrorCode::NotFound)?;
    let provider = config.oauth.get(&name).ok_or(ErrorCode::NotFound)?;
    if provider.direct() {
        return Err(ErrorCode::Unsatisfied);
    }
    if let Some(path) = destination.return_to.as_deref()
        && (provider.upstream().is_some()
            || !matches!(
                path,
                "/auth/callback" | "/profile" | "/dashboard" | "/purchase"
            ))
    {
        return Err(ErrorCode::InvalidInput);
    }
    let register = matches!(input, Start::Register { .. });
    let (session, account) = match (input, provider.upstream()) {
        (Start::Login { terms_revision } | Start::Register { terms_revision }, None) => {
            if config.publication.admin_only {
                return Err(ErrorCode::Forbidden);
            }
            config.publication.check(terms_revision.as_deref())?;
            if register && !provider.registration() {
                return Err(ErrorCode::Forbidden);
            }

            (None, None)
        }
        (Start::Bind, None) => {
            let session = session_digest(&headers)?;
            identity.load(&session).await?;
            (Some(session), None)
        }
        (Start::Account { account_id }, Some(platform)) => {
            let session = session_digest(&headers)?;
            if !identity.load(&session).await?.admin {
                return Err(ErrorCode::Forbidden);
            }
            let account = id(&account_id)?;
            if !catalog_store
                .accounts(Some(account.try_into()?))
                .await?
                .iter()
                .any(|row| {
                    row.enabled
                        && !row.direct
                        && row.parent_id.is_none()
                        && row.platform == platform
                })
            {
                return Err(ErrorCode::Unsatisfied);
            }
            (Some(session), Some(account))
        }
        _ => return Err(ErrorCode::InvalidInput),
    };
    let (state, browser, verifier) = (random_value(), random_value(), random_value());
    let url = provider.authorize(&state, &verifier).into();
    oauth
        .start_flow(
            &digest(&state),
            &digest(&browser),
            Flow {
                provider: format!(
                    "{name}/{}/{}",
                    provider.namespace(),
                    config.publication.revision().unwrap_or_default()
                ),
                verifier: config.seal(state.as_bytes(), verifier.into_bytes())?,
                session_digest: session,
                account_id: account,
                register,
                return_path: destination.return_to,
            },
        )
        .await?;
    let secure = if config.origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    let path = provider
        .callback()
        .strip_prefix(&config.origin)
        .ok_or(ErrorCode::Unavailable)?;
    let cookie =
        format!("flow={browser}; HttpOnly; SameSite=Lax; Path={path}; Max-Age=600{secure}");
    Ok(([("set-cookie", cookie)], Json(AuthorizationLink { url })).into_response())
}

pub async fn callback(
    State(factors): State<storage::PgFactors>,
    State(issuer): State<super::control::identity::Issuer>,
    State(AccountLink {
        oauth,
        account_bindings,
        account_egress,
        proxy_routes,
    }): State<AccountLink>,
    Path(name): Path<String>,
    headers: HeaderMap,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    Query(query): Query<Callback>,
) -> Result<Response> {
    let config = issuer.integrations.as_ref().ok_or(ErrorCode::NotFound)?;
    let provider = config.oauth.get(&name).ok_or(ErrorCode::NotFound)?;
    if provider.callback().strip_prefix(&issuer.origin) != Some(uri.path()) {
        return Err(ErrorCode::NotFound);
    }
    let browser = cookie(&headers, "flow")?.ok_or(ErrorCode::Unauthenticated)?;
    let browser_return = headers
        .get("accept")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.contains("text/html"));
    let namespace = provider.namespace();
    let mut flow = oauth
        .take_flow(
            &digest(&query.state),
            &digest(browser),
            &format!(
                "{name}/{namespace}/{}",
                config.publication.revision().unwrap_or_default()
            ),
        )
        .await?;
    if let Some(session) = &flow.session_digest {
        // A cross-site return carries the Lax flow cookie, but the site's
        // Strict session cookie may be absent. The original session must
        // still be live. Never switch to a different session at callback.
        if let Some(current) = cookie(&headers, "session")?
            && digest(current) != *session
        {
            return Err(ErrorCode::Unauthenticated);
        }
        let actor = issuer.identity.load(session).await?;
        if flow.account_id.is_some() && !actor.admin {
            return Err(ErrorCode::Forbidden);
        }
    }
    if query.error.is_some() {
        return Err(ErrorCode::Forbidden);
    }
    let code = query
        .code
        .filter(|c| !c.is_empty())
        .ok_or(ErrorCode::Forbidden)?;
    let verifier = std::str::from_utf8(config.open(query.state.as_bytes(), &mut flow.verifier)?)
        .map_err(|_| ErrorCode::Unavailable)?;
    let routed;
    let provider = if let Some(account) = flow.account_id {
        routed = config
            .routed(
                &proxy_routes,
                provider,
                &account_egress.egress(account.try_into()?).await?,
            )
            .await?
            .0;
        &routed
    } else {
        provider
    };
    let mut response = if let Some(platform) = provider.upstream() {
        let tokens = provider.exchange(&code, &query.state, verifier).await?;
        let account = flow.account_id.ok_or(ErrorCode::Forbidden)?;
        let session = flow.session_digest.ok_or(ErrorCode::Unauthenticated)?;
        let context = format!("{account}/{namespace}");
        let sealed = config.seal(
            context.as_bytes(),
            serde_json::to_vec(&tokens).map_err(|_| ErrorCode::Unavailable)?,
        )?;
        account_bindings
            .authorize_account(
                &session,
                platform,
                account.try_into()?,
                &name,
                &sealed,
                tokens.expires_at.ok_or(ErrorCode::InvalidInput)?,
            )
            .await?;
        StatusCode::NO_CONTENT.into_response()
    } else {
        let external = provider.identity(&code, &query.state, verifier).await?;
        let subject = external.subject;
        let display = external.display;
        if let Some(session) = flow.session_digest {
            oauth
                .bind_identity(
                    &session,
                    &namespace,
                    &subject,
                    config.publication.first_binding_group,
                    external.organization,
                )
                .await?;
            StatusCode::NO_CONTENT.into_response()
        } else {
            if flow.register
                && (!provider.registration()
                    || (provider.social()
                        && config.email.as_ref().is_some_and(|m| {
                            !m.config.registration_open
                                || m.config.require_invitation
                                || m.challenge_required()
                                || m.config.registration_terms.is_some()
                        })))
            {
                return Err(ErrorCode::Forbidden);
            }
            let (user, revision, generation) = oauth
                .external_login(
                    &namespace,
                    &subject,
                    flow.register,
                    display,
                    config.publication.external_group,
                    external.organization,
                )
                .await?;
            if let Some(rev) = config.publication.revision() {
                issuer.members.login_consent(user, &rev).await?;
            }
            if let Some(challenge) = super::control::factors::challenge(
                &factors,
                &issuer.origin,
                user,
                generation,
                browser_return,
            )
            .await?
            {
                return Ok(challenge);
            }
            identity::issue(&issuer, user, revision, None, Some(generation)).await?
        }
    };
    if browser_return {
        *response.status_mut() = StatusCode::SEE_OTHER;
        let path = if provider.upstream().is_some() {
            "/admin/accounts"
        } else {
            flow.return_path.as_deref().unwrap_or("/auth/callback")
        };
        response.headers_mut().insert(
            "location",
            path.parse().map_err(|_| ErrorCode::Unavailable)?,
        );
        *response.body_mut() = axum::body::Body::empty();
    }
    Ok(response)
}
