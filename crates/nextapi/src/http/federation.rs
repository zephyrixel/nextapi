use super::{
    common::*,
    control::identity,
    dto::{ErrorCode, ErrorEnvelope},
};
use crate::integrations::Integrations;
use chrono::{Duration, Utc};
use providers::oauth::Error;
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
    pub(super) url: String,
}
#[derive(Deserialize)]
pub struct Callback {
    pub(super) state: String,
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
    State(app): State<Services>,
    User(actor): User,
) -> Result<Json<Vec<String>>> {
    let Some(config) = app.integrations() else {
        return Ok(Json(Vec::new()));
    };
    let linked = app.store.identity_issuers(actor.id).await?;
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
    State(app): State<Services>,
    Path(name): Path<String>,
    headers: HeaderMap,
    Query(destination): Query<Destination>,
    Json(input): Json<Start>,
) -> Result<Response> {
    let config = app.integrations().ok_or(ErrorCode::NotFound)?;
    let provider = config.oauth.get(&name).ok_or(ErrorCode::NotFound)?;
    if let Some(path) = destination.return_to.as_deref()
        && (provider.upstream().is_some()
            || !matches!(
                path,
                "/auth/callback" | "/profile" | "/dashboard" | "/purchase"
            ))
    {
        return Err(ErrorCode::InvalidInput);
    }
    let register = matches!(input, Start::Register);
    let (session, account) = match (input, provider.upstream()) {
        (Start::Login | Start::Register, None) => {
            if register && !provider.registration() {
                return Err(ErrorCode::Forbidden);
            }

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
                .any(|row| row.enabled && row.platform == platform)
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
                return_path: destination.return_to,
            },
        )
        .await?;
    let secure = if app.origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    let path = provider
        .callback()
        .strip_prefix(&app.origin)
        .ok_or(ErrorCode::Unavailable)?;
    let cookie =
        format!("flow={browser}; HttpOnly; SameSite=Lax; Path={path}; Max-Age=600{secure}");
    Ok(([("set-cookie", cookie)], Json(AuthorizationLink { url })).into_response())
}

pub async fn callback(
    State(app): State<Services>,
    Path(name): Path<String>,
    headers: HeaderMap,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    Query(query): Query<Callback>,
) -> Result<Response> {
    let config = app.integrations().ok_or(ErrorCode::NotFound)?;
    let provider = config.oauth.get(&name).ok_or(ErrorCode::NotFound)?;
    if provider.callback().strip_prefix(&app.origin) != Some(uri.path()) {
        return Err(ErrorCode::NotFound);
    }
    let browser = cookie(&headers, "flow")?.ok_or(ErrorCode::Unauthenticated)?;
    let namespace = provider.namespace();
    let mut flow = app
        .store
        .take_flow(
            &digest(&query.state),
            &digest(browser),
            &format!("{name}/{namespace}"),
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
        let actor = app.store.session(session).await?;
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
            identity::issue(&app, user, revision, None, None).await?
        }
    };
    if headers
        .get("accept")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.contains("text/html"))
    {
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

#[derive(Serialize, ToSchema)]
pub struct Health {
    status: String,
    expires_at: String,
    checked_at: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct AuthorizationStatus {
    health: Health,
    pauses: Vec<ModelPause>,
}

#[derive(Serialize, ToSchema)]
pub struct ModelPause {
    model: String,
    reason: String,
    retry_at: Option<String>,
}

#[utoipa::path(get,path="/api/v2/admin/accounts/{id}/authorization",operation_id="authorizationStatus",
    params(("id"=String,Path)),responses((status=200,body=AuthorizationStatus),(status="default",body=ErrorEnvelope)))]
pub async fn status(
    State(app): State<Services>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<AuthorizationStatus>> {
    let (state, pauses) = app.store.authorization_status(id).await?;
    Ok(Json(AuthorizationStatus {
        health: Health {
            status: state.health,
            expires_at: state.expires_at.to_rfc3339(),
            checked_at: state.checked_at.map(|t| t.to_rfc3339()),
        },
        pauses: pauses
            .into_iter()
            .map(|p| ModelPause {
                model: p.model,
                reason: p.reason,
                retry_at: p.retry_at.map(|t| t.to_rfc3339()),
            })
            .collect(),
    }))
}

enum Check {
    Probe,
    Refresh,
    Scheduled,
}

#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/health",operation_id="checkAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn check(
    State(app): State<Services>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    inspect(&app, id, Check::Probe).await.map(Json)
}
#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/refresh",operation_id="refreshAccount",
    params(("id"=String,Path)),responses((status=200,body=Health),(status="default",body=ErrorEnvelope)))]
pub async fn refresh(
    State(app): State<Services>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Health>> {
    inspect(&app, id, Check::Refresh).await.map(Json)
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RefreshBatch {
    account_ids: Vec<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RefreshResult {
    Checked {
        account_id: String,
        health: Health,
    },
    Rejected {
        account_id: String,
        error: ErrorCode,
    },
}

#[utoipa::path(post,path="/api/v2/admin/accounts/refresh",operation_id="refreshAccounts",
    request_body=RefreshBatch, responses((status=200,body=Vec<RefreshResult>),(status="default",body=ErrorEnvelope)))]
pub async fn refresh_batch(
    State(app): State<Services>,
    Admin(_): Admin,
    Json(batch): Json<RefreshBatch>,
) -> Result<Json<Vec<RefreshResult>>> {
    if !(1..=16).contains(&batch.account_ids.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let ids = batch
        .account_ids
        .iter()
        .map(|v| id(v))
        .collect::<Result<Vec<_>>>()?;
    if ids.iter().collect::<std::collections::BTreeSet<_>>().len() != ids.len() {
        return Err(ErrorCode::InvalidInput);
    }
    let mut results = Vec::with_capacity(ids.len());
    for group in ids.chunks(4) {
        let mut checks = Vec::new();
        for &account in group {
            let service = app.clone();
            let task = app
                .tasks
                .spawn(async move { inspect(&service, account, Check::Refresh).await });
            checks.push((account.to_string(), task));
        }
        for (account_id, check) in checks {
            results.push(match check.await.map_err(|_| ErrorCode::Unavailable)? {
                Ok(health) => RefreshResult::Checked { account_id, health },
                Err(error) => RefreshResult::Rejected { account_id, error },
            });
        }
    }
    Ok(Json(results))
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
    let mut tokens = config.tokens(auth.account_id, provider, std::mem::take(&mut auth.sealed))?;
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

async fn inspect(app: &Services, account: i64, mode: Check) -> Result<Health> {
    let config = app.integrations().ok_or(ErrorCode::NotFound)?;
    if app.shutdown.is_cancelled() {
        return Err(ErrorCode::Unavailable);
    }
    let mut auth = app
        .store
        .claim_authorization(account, matches!(mode, Check::Scheduled))
        .await?;
    let status = match probe(
        &app.store,
        config,
        &mut auth,
        matches!(mode, Check::Refresh),
    )
    .await
    {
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
                    let _ = inspect(&service, account, Check::Scheduled).await;
                });
            }
            while checks.join_next().await.is_some() {}
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct IntegrationOptions {
    enabled: bool,
    email_registration: bool,
    email_recovery: bool,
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
    product_id: String,
    product_revision: String,
    title: String,
    credit: super::dto::Tender,
    bonus_minor: String,
    fee_bps: i32,
    timeout_minutes: i32,
    method: super::dto::PaymentMethod,
    total: super::dto::Tender,
}

#[utoipa::path(get,path="/api/v2/public/integrations",operation_id="integrationOptions",
    responses((status=200,body=IntegrationOptions),(status="default",body=ErrorEnvelope)))]
pub async fn options(State(app): State<Services>) -> Result<Json<IntegrationOptions>> {
    let mut providers = Vec::new();
    let mut methods = Vec::new();
    if let Some(config) = app.integrations() {
        for (name, provider) in &config.oauth {
            providers.push(LoginOption {
                name: name.clone(),
                platform: provider.upstream().map(String::from),
                registration: provider.registration(),
            })
        }
        let mut published = std::collections::BTreeSet::new();
        let enabled = !config.rails.is_empty() && app.store.billing_enabled().await?;
        for rail in config
            .rails
            .iter()
            .filter(|r| enabled && r.instance.accepts_new)
        {
            let p = &rail.product;
            if !published.insert((rail.method, &p.id)) {
                continue;
            }
            methods.push(PaymentOption {
                product_id: p.id.clone(),
                product_revision: rail.product_revision.clone(),
                title: p.title.clone(),
                credit: super::dto::Tender {
                    currency: "USD".into(),
                    minor_units: (p.principal_minor + p.bonus_minor).to_string(),
                    scale: 2,
                },
                bonus_minor: p.bonus_minor.to_string(),
                fee_bps: p.fee_bps,
                timeout_minutes: p.timeout_minutes,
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
        enabled: app.integrations().is_some(),
        email_registration: app
            .integrations()
            .and_then(|i| i.email.as_ref())
            .is_some_and(|m| m.config.registration_open),
        email_recovery: app.integrations().is_some_and(|i| i.email.is_some()),
        providers,
        methods,
    }))
}
