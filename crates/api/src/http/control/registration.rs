use crate::http::{
    error::{Error, ErrorEnvelope},
    session::Admin,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
type Result<T> = std::result::Result<T, Error>;
use crate::http::dto::{Money, usd_money};
use application::registration::email::{self, RegistrationService};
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

impl From<Purpose> for access::registration::Purpose {
    fn from(value: Purpose) -> Self {
        match value {
            Purpose::Register => Self::Register,
            Purpose::Reset => Self::Reset,
        }
    }
}

#[utoipa::path(post,path="/api/v2/email/requests",operation_id="requestEmail",request_body=EmailRequest,
    responses((status=202),(status="default",body=ErrorEnvelope)))]
pub async fn request_email<R: RegistrationService>(
    State(op): State<R>,
    headers: HeaderMap,
    axum::Extension(ip): axum::Extension<std::net::IpAddr>,
    Json(b): Json<EmailRequest>,
) -> Result<StatusCode> {
    let input = email::Request {
        signup: email::SignupChecks {
            promotion: b.promotion,
            invitation: b.invitation,
            challenge: b.challenge,
        },
        address: b.address,
        purpose: b.purpose.into(),
    };
    op.request(input, ip, super::templates::language(&headers))
        .await?;
    Ok(StatusCode::ACCEPTED)
}
#[utoipa::path(post,path="/api/v2/email/confirm",operation_id="confirmEmail",request_body=EmailConfirmation,
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn confirm_email<R: RegistrationService>(
    State(op): State<R>,
    Json(b): Json<EmailConfirmation>,
) -> Result<StatusCode> {
    op.confirm(email::Confirmation {
        address: b.address,
        purpose: b.purpose.into(),
        code: b.code,
        password: b.password,
        terms_revision: b.terms_revision,
        referral: b.referral,
        promotion: b.promotion,
        invitation: b.invitation,
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Invitation {
    code: String,
}
#[utoipa::path(post,path="/api/v2/email/invitations/check",operation_id="checkInvitation",
 request_body=Invitation,responses((status=200,body=crate::http::dto::Money),(status="default",body=ErrorEnvelope)))]
pub async fn check_invitation<R: RegistrationService>(
    State(op): State<R>,
    Json(b): Json<Invitation>,
) -> Result<Json<Money>> {
    Ok(Json(usd_money(op.invitation(b.code).await?)))
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PromotionCheck {
    address: String,
    code: String,
}
#[utoipa::path(post,path="/api/v2/email/promotions/check",operation_id="checkPromotion",
 request_body=PromotionCheck,responses((status=200,body=crate::http::dto::Money),(status="default",body=ErrorEnvelope)))]
pub async fn check_promotion<R: RegistrationService>(
    State(op): State<R>,
    Json(b): Json<PromotionCheck>,
) -> Result<Json<Money>> {
    Ok(Json(usd_money(op.promotion(&b.address, b.code).await?)))
}
#[derive(Serialize, ToSchema)]
pub struct DomainStatus {
    users: i64,
    limit: Option<u32>,
    allowed: bool,
}
#[utoipa::path(get,path="/api/v2/admin/email-domains/{domain}",operation_id="emailDomain",
 params(("domain"=String,Path)),responses((status=200,body=DomainStatus),(status="default",body=ErrorEnvelope)))]
pub async fn domain<R: RegistrationService>(
    State(op): State<R>,
    Admin(_): Admin,
    Path(raw): Path<String>,
) -> Result<Json<DomainStatus>> {
    let (domain, users) = op.domain(&raw).await?;
    Ok(Json(DomainStatus {
        users,
        limit: domain.limit,
        allowed: domain.allowed,
    }))
}

pub fn routes<R: RegistrationService>(registration: R) -> Router {
    Router::new()
        .route("/admin/email-domains/{domain}", get(domain::<R>))
        .route("/email/promotions/check", post(check_promotion::<R>))
        .route("/email/invitations/check", post(check_invitation::<R>))
        .route("/email/requests", post(request_email::<R>))
        .route("/email/confirm", post(confirm_email::<R>))
        .with_state(registration)
}
