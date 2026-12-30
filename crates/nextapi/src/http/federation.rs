use super::{
    common::*,
    control::identity,
    dto::{ErrorCode, ErrorEnvelope},
};
use crate::integrations::Integrations;
use chrono::{Duration, Utc};
use providers::oauth::{Error, Tokens};
use serde::{Deserialize, Serialize};
use storage::pg::oauth::{Authorization, Flow};
use utoipa::ToSchema;

#[derive(Deserialize, ToSchema)]
#[serde(tag = "purpose", rename_all = "snake_case", deny_unknown_fields)]
pub enum Start {
    Login,
    Register,
    Bind,
    Account { account_id: String },
}
#[derive(Serialize, ToSchema)]
pub struct AuthorizationLink {
    url: String,
}
#[derive(Deserialize)]
pub struct Callback {
    state: String,
    code: Option<String>,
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

#[utoipa::path(post,path="/api/v2/oauth/{provider}/start",operation_id="startAuthorization",
    params(("provider"=String,Path)),request_body=Start,
    responses((status=200,body=AuthorizationLink),(status="default",body=ErrorEnvelope)))]
pub async fn start(
    State(app): State<Services>,
    Path(name): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Start>,
) -> Result<Response> {
    let config = app.integrations.as_ref().ok_or(ErrorCode::NotFound)?;
    let provider = config.oauth.get(&name).ok_or(ErrorCode::NotFound)?;
    let register = matches!(input, Start::Register);
    let (session, account) = match (input, provider.upstream()) {
        (Start::Login | Start::Register, None) => {
            if register && !provider.registration() {
                return Err(ErrorCode::Forbidden);
            }
            app.waiting.throttle_login().await?;
            (None, None)
        }
        (Start::Bind, None) => {
            let session = session_digest(&headers)?;
            app.store.session(&session).await?;
            (Some(session), None)
        }
        (Start::Account { account_id }, Some(platform)) => {
            let session = session_digest(&headers)?;
            if !app.store.session(&session).await?.admin {
                return Err(ErrorCode::Forbidden);
            }
            let account = id(&account_id)?;
            if !app
                .store
                .accounts(Some(account))
                .await?
                .iter()
                .any(|row| row.platform == platform)
            {
                return Err(ErrorCode::Unsatisfied);
            }
            (Some(session), Some(account))
        }
        _ => return Err(ErrorCode::InvalidInput),
    };
    let (state, browser, verifier) = (random_value(), random_value(), random_value());
    let url = provider.authorize(&state, &verifier).into();
    app.store
        .start_flow(
            &digest(&state),
            &digest(&browser),
            Flow {
                provider: format!("{name}/{}", provider.namespace()),
                verifier: config.seal(state.as_bytes(), verifier.into_bytes())?,
                session_digest: session,
                account_id: account,
                register,
            },
        )
        .await?;
    let secure = if app.origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "flow={browser}; HttpOnly; SameSite=Lax; Path=/api/v2/oauth/{name}/callback; Max-Age=600{secure}"
    );
    Ok(([("set-cookie", cookie)], Json(AuthorizationLink { url })).into_response())
}

pub async fn callback(
    State(app): State<Services>,
    Path(name): Path<String>,
    headers: HeaderMap,
    Query(query): Query<Callback>,
) -> Result<Response> {
    let config = app.integrations.as_ref().ok_or(ErrorCode::NotFound)?;
    let provider = config.oauth.get(&name).ok_or(ErrorCode::NotFound)?;
    let browser = headers
        .get("cookie")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.split(';').find_map(|v| v.trim().strip_prefix("flow=")))
        .ok_or(ErrorCode::Unauthenticated)?;
    let namespace = provider.namespace();
    let mut flow = app
        .store
        .take_flow(
            &digest(&query.state),
            &digest(browser),
            &format!("{name}/{namespace}"),
        )
        .await?;
    let code = query.code.ok_or(ErrorCode::Forbidden)?;
    let verifier = std::str::from_utf8(config.open(query.state.as_bytes(), &mut flow.verifier)?)
        .map_err(|_| ErrorCode::Unavailable)?;
    let tokens = provider.exchange(&code, &query.state, verifier).await?;
    let mut response = if let Some(platform) = provider.upstream() {
        let account = flow.account_id.ok_or(ErrorCode::Forbidden)?;
        let session = flow.session_digest.ok_or(ErrorCode::Unauthenticated)?;
        let context = format!("{account}/{namespace}");
        let sealed = config.seal(
            context.as_bytes(),
            serde_json::to_vec(&tokens).map_err(|_| ErrorCode::Unavailable)?,
        )?;
        app.store
            .authorize_account(
                &session,
                platform,
                account,
                &name,
                &sealed,
                tokens.expires_at.ok_or(ErrorCode::InvalidInput)?,
            )
            .await?;
        StatusCode::NO_CONTENT.into_response()
    } else {
        let subject = provider.subject(&tokens).await?;
        if let Some(session) = flow.session_digest {
            app.store
                .bind_identity(&session, &namespace, &subject)
                .await?;
            StatusCode::NO_CONTENT.into_response()
        } else {
            if flow.register && !provider.registration() {
                return Err(ErrorCode::Forbidden);
            }
            let (user, revision) = app
                .store
                .external_login(&namespace, &subject, flow.register)
                .await?;
            identity::issue(&app, user, revision, None).await?
        }
    };
    response
        .headers_mut()
        .insert("referrer-policy", "no-referrer".parse().unwrap());
    if headers
        .get("accept")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.contains("text/html"))
    {
        *response.status_mut() = StatusCode::SEE_OTHER;
        let path = if provider.upstream().is_some() {
            "/admin/accounts"
        } else {
            "/auth/callback"
        };
        response
            .headers_mut()
            .insert("location", axum::http::HeaderValue::from_static(path));
        *response.body_mut() = axum::body::Body::empty();
    }
    Ok(response)
}

#[derive(Serialize, ToSchema)]
pub struct Health {
    status: String,
    expires_at: String,
    checked_at: Option<String>,
}

#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/health",operation_id="checkAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn check(
    State(app): State<Services>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    inspect(&app, id, false).await.map(Json)
}
#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/refresh",operation_id="refreshAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn refresh(
    State(app): State<Services>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    inspect(&app, id, true).await.map(Json)
}
#[utoipa::path(delete,path="/api/v2/admin/accounts/{id}/authorization",operation_id="disconnectAccount",
    params(("id"=String,Path)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn disconnect(
    State(app): State<Services>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    app.store
        .revoke_authorization(actor.id, actor.revision, id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn probe(
    store: &storage::PgStore,
    config: &Integrations,
    auth: &mut Authorization,
    force: bool,
) -> Result<(), Error> {
    let provider = config.oauth.get(&auth.provider).ok_or(Error::Unavailable)?;
    let context = format!("{}/{}", auth.account_id, provider.namespace());
    let mut data = std::mem::take(&mut auth.sealed);
    let mut tokens: Tokens = serde_json::from_slice(config.open(context.as_bytes(), &mut data)?)
        .map_err(|_| Error::Invalid)?;
    if !force && auth.expires_at > Utc::now() + Duration::minutes(2) {
        match provider.check(&tokens).await {
            Err(Error::Revoked) => {}
            result => return result,
        }
    }
    tokens = provider.refresh(&tokens).await?;
    auth.sealed = config.seal(
        context.as_bytes(),
        serde_json::to_vec(&tokens).map_err(|_| Error::Invalid)?,
    )?;
    auth.expires_at = tokens.expires_at.ok_or(Error::Invalid)?;
    store
        .save_rotation(auth)
        .await
        .map_err(|_| Error::Unavailable)?;
    provider.check(&tokens).await
}

async fn inspect(app: &Services, account: i64, force: bool) -> Result<Health> {
    let config = app.integrations.as_ref().ok_or(ErrorCode::NotFound)?;
    let mut auth = app.store.claim_authorization(account).await?;
    let status = match probe(&app.store, config, &mut auth, force).await {
        Ok(()) => "healthy",
        Err(Error::Revoked) => "revoked",
        Err(Error::Limited) => "limited",
        Err(Error::Denied) => "denied",
        Err(Error::Invalid | Error::Unavailable) => "unavailable",
    };
    let checked_at = app.store.complete_check(&auth, status).await?;
    Ok(Health {
        status: status.into(),
        expires_at: auth.expires_at.to_rfc3339(),
        checked_at: Some(checked_at.to_rfc3339()),
    })
}

pub async fn maintain(app: Services) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! { _=app.shutdown.cancelled()=>break, _=tick.tick()=>{} }
        if let Ok(accounts) = app.store.due_authorizations().await {
            let mut checks = tokio::task::JoinSet::new();
            for account in accounts {
                if checks.len() >= 4 {
                    checks.join_next().await;
                }
                if app.shutdown.is_cancelled() {
                    break;
                }
                let service = app.clone();
                checks.spawn(async move {
                    let _ = inspect(&service, account, false).await;
                });
            }
            while checks.join_next().await.is_some() {}
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct IntegrationOptions {
    enabled: bool,
    providers: Vec<LoginOption>,
    methods: Vec<PaymentOption>,
}

#[derive(Serialize, ToSchema)]
pub struct LoginOption {
    name: String,
    platform: Option<String>,
    registration: bool,
}

#[derive(Serialize, ToSchema)]
pub struct PaymentOption {
    method: super::dto::PaymentMethod,
    total: super::dto::Tender,
}

#[utoipa::path(get,path="/api/v2/public/integrations",operation_id="integrationOptions",
    responses((status=200,body=IntegrationOptions),(status="default",body=ErrorEnvelope)))]
pub async fn options(State(app): State<Services>) -> Result<Json<IntegrationOptions>> {
    let mut providers = Vec::new();
    let mut methods = Vec::new();
    if let Some(config) = &app.integrations {
        for (name, provider) in &config.oauth {
            providers.push(LoginOption {
                name: name.clone(),
                platform: provider.upstream().map(String::from),
                registration: provider.registration(),
            })
        }
        for rail in config.rails.values().filter(|r| r.instance.accepts_new) {
            methods.push(PaymentOption {
                method: serde_json::from_value(serde_json::json!(rail.method))
                    .map_err(|_| ErrorCode::Unavailable)?,
                total: super::dto::Tender {
                    currency: rail.price.currency.code().into(),
                    minor_units: rail.price.minor_units.to_string(),
                    scale: rail.price.scale,
                },
            })
        }
    }
    Ok(Json(IntegrationOptions {
        enabled: app.integrations.is_some(),
        providers,
        methods,
    }))
}
