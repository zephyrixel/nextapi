//! One-time authorization flows and identity callbacks.
pub(crate) mod checks;
pub(super) mod options;
pub(crate) mod resets;
use super::{
    common::*,
    control::identity,
    dto::{ErrorCode, ErrorEnvelope},
};
pub use api::http::federation::{AuthorizationLink, Callback, Destination, Start};
use providers::oauth::Error;

#[derive(Clone)]
pub(crate) struct Providers {
    pub(crate) integrations: crate::integrations::Configured,
    pub(crate) oauth: storage::PgOAuth,
}

#[derive(Clone)]
pub(crate) struct AccountLink {
    pub(crate) oauth: storage::PgOAuth,
    pub(crate) account_bindings: storage::PgAccountBindings,
    pub(crate) account_egress: storage::PgAccountEgress,
    pub(crate) proxy_routes: storage::ProxyRoutes,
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
            .connections
            .oauth
            .iter()
            .filter(|(_, provider)| {
                provider.upstream().is_none() && linked.contains(&provider.namespace())
            })
            .map(|(name, _)| name.clone())
            .collect(),
    ))
}

#[utoipa::path(post,path="/api/v2/oauth/{provider}/start",operation_id="startAuthorization",
    params(("provider"=String,Path),Destination),request_body=Start,
    responses((status=200,body=AuthorizationLink),(status="default",body=ErrorEnvelope)))]
pub async fn start(
    State((
        catalog_store,
        identity,
        Providers {
            integrations,
            oauth,
        },
    )): State<(storage::PgCatalog, storage::PgIdentity, Providers)>,
    Path(name): Path<String>,
    headers: HeaderMap,
    Query(destination): Query<Destination>,
    Json(input): Json<Start>,
) -> Result<Response> {
    let config = integrations.as_ref().ok_or(ErrorCode::NotFound)?;
    use runtime::identity::FlowStart;
    let FlowStart {
        url,
        browser,
        callback,
    } = runtime::identity::Start {
        identity: &identity,
        catalog: &catalog_store,
        oauth: &oauth,
        connections: &config.connections,
        sealing: &config.sealing,
        policy: &registration_policy(config),
    }
    .run(&name, input.into(), destination.return_to, || {
        api::http::session::session_digest(&headers).map_err(browser_error)
    })
    .await?;
    let path = callback
        .strip_prefix(&config.origin)
        .ok_or(ErrorCode::Unavailable)?;
    let cookie =
        api::http::federation::flow_cookie(&browser, path, config.origin.starts_with("https:"));
    Ok(([("set-cookie", cookie)], Json(AuthorizationLink { url })).into_response())
}

pub async fn callback(
    State((
        factors,
        issuer,
        AccountLink {
            oauth,
            account_bindings,
            account_egress,
            proxy_routes,
        },
    )): State<(
        storage::PgFactors,
        super::control::identity::Issuer,
        AccountLink,
    )>,
    Path(name): Path<String>,
    headers: HeaderMap,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    Query(query): Query<Callback>,
) -> Result<Response> {
    let config = issuer.integrations.as_ref().ok_or(ErrorCode::NotFound)?;
    let provider = config
        .connections
        .oauth
        .get(&name)
        .ok_or(ErrorCode::NotFound)?;
    if provider.callback().strip_prefix(&issuer.origin) != Some(uri.path()) {
        return Err(ErrorCode::NotFound);
    }
    let browser = api::http::federation::flow_browser(&headers)?;
    let browser_return = api::http::federation::browser_redirect(&headers);
    use runtime::identity::{FlowEnd, ReturnedFlow, SessionEffect};
    let FlowEnd {
        effect,
        redirect: path,
    } = runtime::identity::Callback {
        identity: &issuer.identity,
        oauth: &oauth,
        members: &issuer.members,
        connections: &config.connections,
        sealing: &config.sealing,
        policy: &registration_policy(config),
        authorization: runtime::checks::Authorization {
            bindings: &account_bindings,
            egress: &account_egress,
            proxies: &proxy_routes,
        },
    }
    .run(
        provider,
        ReturnedFlow {
            name: &name,
            state: &query.state,
            browser,
            code: query.code.as_deref(),
            denied: query.error.is_some(),
        },
        || {
            api::http::session::cookie(&headers, "session")
                .map(|cookie| cookie.map(digest))
                .map_err(browser_error)
        },
    )
    .await?;
    let mut response = match effect {
        SessionEffect::Unchanged => StatusCode::NO_CONTENT.into_response(),
        SessionEffect::Issue {
            user,
            revision,
            generation,
        } => {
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
        response.headers_mut().insert(
            "location",
            path.parse().map_err(|_| ErrorCode::Unavailable)?,
        );
        *response.body_mut() = axum::body::Body::empty();
    }
    Ok(response)
}

fn registration_policy(
    config: &crate::integrations::Integrations,
) -> application::registration::ExternalPolicy {
    application::registration::ExternalPolicy {
        admin_only: config.publication.admin_only,
        terms_revision: config.publication.revision(),
        external_group: config.external_groups.registration,
        first_binding_group: config.external_groups.first_binding,
        email_registration_restricted: config.email.as_ref().is_some_and(|mail| {
            !mail.config.registration_open
                || mail.config.require_invitation
                || mail.challenge_required()
                || mail.config.registration_terms.is_some()
        }),
    }
}

fn browser_error(_: api::http::error::Error) -> runtime::Error {
    // Cookie extraction only rejects malformed or missing authentication material.
    runtime::Error::Unauthenticated
}
