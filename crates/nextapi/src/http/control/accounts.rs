use super::state::PersonalProfile;
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope, SessionResult},
};
use serde::{Deserialize, Serialize};
use storage::pg::accounts::Challenge;
use utoipa::ToSchema;

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Register,
    Reset,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailRequest {
    promotion: Option<String>,
    challenge: Option<String>,
    invitation: Option<String>,
    address: String,
    purpose: Purpose,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailConfirmation {
    referral: Option<String>,
    promotion: Option<String>,
    invitation: Option<String>,
    terms_revision: Option<String>,
    address: String,
    purpose: Purpose,
    code: String,
    password: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyLogin {
    flow_id: String,
    code: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordChange {
    current_password: String,
    new_password: String,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    avatar: Option<String>,
    display_name: String,
}

pub(super) async fn queue(
    app: &Services,
    purpose: &'static str,
    address: &str,
    generation: Option<i64>,
    flow: &str,
    locale: &str,
) -> Result<()> {
    let config = app.integrations().ok_or(ErrorCode::Unsatisfied)?;
    let mailer = config.email.as_ref().ok_or(ErrorCode::Unsatisfied)?;
    let code = random_value();
    let (title, message) = super::templates::render(
        app,
        if matches!(purpose, "bind" | "notify") {
            "register"
        } else {
            purpose
        },
        locale,
        &code,
    )
    .await?;
    let digest = digest(format!("{flow}/{code}"));
    let body = serde_json::json!({
        "from":mailer.config.sender,"to":[address],"subject":title,
        "text":message
    });
    let sealed = config.seal(
        &digest,
        serde_json::to_vec(&body).map_err(|_| ErrorCode::Unavailable)?,
    )?;
    app.accounts
        .challenge(Challenge {
            user: if matches!(purpose, "bind" | "notify") {
                Some(id(flow)?)
            } else {
                None
            },
            purpose,
            address,
            generation,
            digest: &digest,
            sealed: &sealed,
        })
        .await?;
    Ok(())
}

fn mailbox<'a>(
    app: &'a Services,
    address: &str,
    purpose: &Purpose,
) -> Result<(&'a crate::mail::Mailer, String)> {
    let mailer = app
        .integrations()
        .and_then(|i| i.email.as_ref())
        .ok_or(ErrorCode::Unsatisfied)?;
    let address = mailer.address(address).ok_or(ErrorCode::InvalidInput)?;
    if matches!(purpose, Purpose::Register)
        && (!mailer.allowed(&address)
            || app.integrations().is_some_and(|c| c.publication.admin_only))
    {
        return Err(ErrorCode::Forbidden);
    }
    Ok((mailer, address))
}

#[utoipa::path(post,path="/api/v2/email/requests",operation_id="requestEmail",request_body=EmailRequest,
    responses((status=202),(status="default",body=ErrorEnvelope)))]
pub async fn request_email(
    State(app): State<Services>,
    headers: HeaderMap,
    axum::Extension(ip): axum::Extension<std::net::IpAddr>,
    Json(body): Json<EmailRequest>,
) -> Result<StatusCode> {
    let (mailer, address) = mailbox(&app, &body.address, &body.purpose)?;
    if matches!(body.purpose, Purpose::Register) {
        let origin = &app.integrations().ok_or(ErrorCode::Unsatisfied)?.origin;
        if !mailer
            .verify_signup(origin, ip, body.challenge.as_deref())
            .await
        {
            return Err(ErrorCode::Forbidden);
        }
        if let Some(value) = body.promotion {
            preview(&app, &address, value).await?;
        }
        if let Some(code) = invitation(mailer, body.invitation)? {
            app.community.invitation(&code).await?;
        }
    }
    let purpose = match body.purpose {
        Purpose::Register => "register",
        Purpose::Reset => "reset",
    };
    queue(
        &app,
        purpose,
        &address,
        None,
        "",
        super::templates::language(&headers),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

pub(super) async fn password_hash(
    budget: std::sync::Arc<tokio::sync::Semaphore>,
    password: String,
    previous: Option<(String, String)>,
) -> Result<String> {
    if !(12..=256).contains(&password.len()) {
        return Err(ErrorCode::InvalidInput);
    }
    let permit = budget
        .try_acquire_owned()
        .map_err(|_| ErrorCode::RateLimited)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if let Some((current, stored)) = previous
            && (!(12..=256).contains(&current.len())
                || !crate::bootstrap::verify(&current, &stored))
        {
            return Err(ErrorCode::Unauthenticated);
        }
        crate::bootstrap::hash(&password).ok_or(ErrorCode::Unavailable)
    })
    .await
    .map_err(|_| ErrorCode::Unavailable)?
}

#[utoipa::path(post,path="/api/v2/email/confirm",operation_id="confirmEmail",request_body=EmailConfirmation,
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn confirm_email(
    State(app): State<Services>,
    Json(body): Json<EmailConfirmation>,
) -> Result<StatusCode> {
    let (mailer, address) = mailbox(&app, &body.address, &body.purpose)?;
    if body.code.len() != 64 {
        return Err(ErrorCode::InvalidInput);
    }
    let digest = digest(format!("/{}", body.code));
    let verifier = password_hash(app.login_budget.clone(), body.password, None).await?;
    match body.purpose {
        Purpose::Register => {
            let terms = mailer.terms_revision();
            if body.terms_revision != terms {
                return Err(ErrorCode::InvalidInput);
            }
            let code = invitation(mailer, body.invitation)?;
            let promotion = body.promotion.map(promotion_digest).transpose()?;
            app.accounts
                .register_email(storage::pg::accounts::Registration {
                    digest: &digest,
                    address: &address,
                    verifier: &verifier,
                    limit: mailer.config.domain_limit,
                    group: mailer.config.default_group_id,
                    promotion: promotion.as_deref(),
                    referral: body.referral.as_deref(),
                    invitation: code.as_deref(),
                    terms: terms.as_deref(),
                })
                .await?
        }
        Purpose::Reset => {
            if body.promotion.is_some() {
                return Err(ErrorCode::InvalidInput);
            }
            app.accounts
                .reset_password(&digest, &address, &verifier)
                .await?
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/v2/sessions/verify",operation_id="verifySession",request_body=VerifyLogin,
    responses((status=201,body=SessionResult),(status="default",body=ErrorEnvelope)))]
pub async fn verify_session(
    State(app): State<Services>,
    headers: HeaderMap,
    Json(mut body): Json<VerifyLogin>,
) -> Result<Response> {
    if body.flow_id == "external" && body.code.len() == 6 {
        body.flow_id = cookie(&headers, "pending")?
            .ok_or(ErrorCode::Unauthenticated)?
            .to_owned();
    }
    if body.flow_id.len() == 64 && body.code.len() == 6 {
        return super::factors::verify(&app, body.flow_id, body.code).await;
    }
    if body.flow_id.len() != 64 || body.code.len() != 64 {
        return Err(ErrorCode::Unauthenticated);
    }
    let key = digest(format!("{}/{}", body.flow_id, body.code));
    let (user, revision, generation) = app.accounts.verify_login(&key).await?;
    super::identity::issue(&app, user, revision, None, Some(generation)).await
}

#[utoipa::path(post,path="/api/v2/me/password",operation_id="changePassword",request_body=PasswordChange,params(("X-Authenticator-Code"=Option<String>,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn change_password(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<PasswordChange>,
) -> Result<StatusCode> {
    super::factors::sensitive(&app, actor.id, &h).await?;
    let login = app.identity.login(&actor.name).await?;
    app.waiting.throttle_subject("login", actor.id, 20).await?;
    let verifier = password_hash(
        app.login_budget.clone(),
        body.new_password,
        Some((body.current_password, login.verifier)),
    )
    .await?;
    app.accounts
        .change_password(actor.id, actor.password_generation, Some(&verifier))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/v2/sessions",operation_id="endAllSessions",
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn end_all(State(app): State<Services>, User(actor): User) -> Result<StatusCode> {
    app.accounts
        .change_password(actor.id, actor.password_generation, None)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(patch,path="/api/v2/me",operation_id="updateProfile",request_body=Profile,
    params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn update_profile(
    State(PersonalProfile(profile)): State<PersonalProfile>,
    User(actor): User,
    headers: HeaderMap,
    Json(body): Json<Profile>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &headers, "rename", Some(actor.id), &body)?;
    if body.avatar.as_deref().is_some_and(|s| {
        !s.is_empty()
            && (s.len() > 512 || !s.starts_with("https://") || reqwest::Url::parse(s).is_err())
    }) || body.display_name.chars().any(char::is_control)
    {
        return Err(ErrorCode::InvalidInput);
    }
    profile
        .rename(cmd, text(body.display_name.trim().to_owned())?, body.avatar)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/v2/me/identities/{provider}",operation_id="unlinkIdentity",
    params(("provider"=String,Path),("Idempotency-Key"=String,Header),("X-Authenticator-Code"=Option<String>,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn unlink(
    State(app): State<Services>,
    User(actor): User,
    headers: HeaderMap,
    Path(provider): Path<String>,
) -> Result<StatusCode> {
    let config = app.integrations().ok_or(ErrorCode::NotFound)?;
    let client = config
        .oauth
        .get(&provider)
        .filter(|p| p.upstream().is_none())
        .ok_or(ErrorCode::NotFound)?;
    super::factors::sensitive(&app, actor.id, &headers).await?;
    let issuer = client.namespace();
    let cmd = command(&actor, &headers, "unlink", Some(actor.id), &issuer)?;
    let available: Vec<_> = config
        .oauth
        .values()
        .filter(|p| p.upstream().is_none())
        .map(|p| p.namespace())
        .collect();
    app.accounts
        .unlink_identity(cmd, &issuer, &available)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn invitation(mailer: &crate::mail::Mailer, code: Option<String>) -> Result<Option<Vec<u8>>> {
    match code {
        Some(value) if value.len() == 64 => Ok(Some(digest(value))),
        None if !mailer.config.require_invitation => Ok(None),
        _ => Err(ErrorCode::InvalidInput),
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Invitation {
    code: String,
}

#[utoipa::path(post,path="/api/v2/email/invitations/check",operation_id="checkInvitation",
 request_body=Invitation,responses((status=200,body=crate::http::dto::Money),(status="default",body=ErrorEnvelope)))]
pub async fn check_invitation(
    State(app): State<Services>,
    Json(body): Json<Invitation>,
) -> Result<Json<crate::http::dto::Money>> {
    let mailer = app
        .integrations()
        .and_then(|i| i.email.as_ref())
        .filter(|m| m.config.registration_open)
        .ok_or(ErrorCode::Forbidden)?;
    let key = invitation(mailer, Some(body.code))?.ok_or(ErrorCode::InvalidInput)?;
    Ok(Json(money(app.community.invitation(&key).await?)))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PromotionCheck {
    address: String,
    code: String,
}

fn promotion_digest(code: String) -> Result<Vec<u8>> {
    if code.len() != 64 {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(digest(code))
}
async fn preview(app: &Services, address: &str, code: String) -> Result<crate::http::dto::Money> {
    let (_, domain) = address.split_once('@').ok_or(ErrorCode::InvalidInput)?;
    Ok(money(
        app.promotions
            .promotion_reward(domain, &promotion_digest(code)?)
            .await?,
    ))
}

#[utoipa::path(post,path="/api/v2/email/promotions/check",operation_id="checkPromotion",
 request_body=PromotionCheck,responses((status=200,body=crate::http::dto::Money),(status="default",body=ErrorEnvelope)))]
pub async fn check_promotion(
    State(app): State<Services>,
    Json(body): Json<PromotionCheck>,
) -> Result<Json<crate::http::dto::Money>> {
    let (_, address) = mailbox(&app, &body.address, &Purpose::Register)?;
    Ok(Json(preview(&app, &address, body.code).await?))
}

#[derive(Serialize, ToSchema)]
pub struct DomainStatus {
    users: i64,
    limit: Option<u32>,
    allowed: bool,
}

#[utoipa::path(get,path="/api/v2/admin/email-domains/{domain}",operation_id="emailDomain",
 params(("domain"=String,Path)),responses((status=200,body=DomainStatus),(status="default",body=ErrorEnvelope)))]
pub async fn domain(
    State(app): State<Services>,
    Admin(_): Admin,
    Path(raw): Path<String>,
) -> Result<Json<DomainStatus>> {
    let mailer = app
        .integrations()
        .and_then(|i| i.email.as_ref())
        .ok_or(ErrorCode::Unsatisfied)?;
    let domain = raw.to_ascii_lowercase();
    if !crate::mail::domain_ok(&domain) {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(Json(DomainStatus {
        users: app.promotions.domain_users(&domain).await?,
        limit: mailer.config.domain_limit,
        allowed: mailer.allowed(&format!("@{domain}")),
    }))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields, tag = "action", rename_all = "snake_case")]
pub enum BindEmail {
    Request { address: String, password: String },
    Confirm { address: String, code: String },
}
#[utoipa::path(post,path="/api/v2/me/email",operation_id="bindEmail",request_body=BindEmail,
 params(("X-Authenticator-Code"=Option<String>,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn bind(
    State(app): State<Services>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<BindEmail>,
) -> Result<StatusCode> {
    let raw = match &body {
        BindEmail::Request { address, .. } | BindEmail::Confirm { address, .. } => address,
    };
    let (mailer, address) = mailbox(&app, raw, &Purpose::Reset)?;
    if !mailer.accepts_domain(&address) {
        return Err(ErrorCode::Forbidden);
    }
    let flow = actor.id.to_string();
    match body {
        BindEmail::Request { password, .. } => {
            if !password.is_empty()
                || !app
                    .presence
                    .can_complete_email(&session_digest(&h)?, actor.id)
                    .await?
            {
                super::factors::reauthenticate(&app, &actor, password).await?;
            }
            super::factors::sensitive(&app, actor.id, &h).await?;
            queue(
                &app,
                "bind",
                &address,
                Some(actor.password_generation),
                &flow,
                super::templates::language(&h),
            )
            .await?;
        }
        BindEmail::Confirm { code, .. } => {
            if code.len() != 64 {
                return Err(ErrorCode::InvalidInput);
            }
            app.accounts
                .confirm_binding(
                    actor.id,
                    &address,
                    &digest(format!("{flow}/{code}")),
                    mailer.config.domain_limit,
                )
                .await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}
