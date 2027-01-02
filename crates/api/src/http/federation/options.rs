use crate::http::{
    dto::Tender,
    error::{Error, ErrorEnvelope},
    payment::PaymentMethod,
};
use application::{checkout::Products, registration};
use axum::{Json, Router, extract::State, routing::get};
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
#[serde(tag = "provider", rename_all = "snake_case")]
pub enum Widget {
    Tencent {
        app_id: String,
    },
    Aliyun {
        region: Region,
        prefix: String,
        scene_id: String,
    },
}
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Region {
    Cn,
    Sgp,
}

impl From<registration::ChallengeProvider> for Widget {
    fn from(widget: registration::ChallengeProvider) -> Self {
        match widget {
            registration::ChallengeProvider::Tencent { app_id } => Self::Tencent { app_id },
            registration::ChallengeProvider::Aliyun {
                region,
                prefix,
                scene_id,
            } => Self::Aliyun {
                region: match region {
                    registration::Region::Cn => Region::Cn,
                    registration::Region::Sgp => Region::Sgp,
                },
                prefix,
                scene_id,
            },
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct IntegrationOptions {
    enabled: bool,
    email_registration: bool,
    invitation_required: bool,
    registration_terms: Option<String>,
    terms_revision: Option<String>,
    turnstile_site_key: Option<String>,
    captcha: Option<Widget>,
    email_recovery: bool,
    providers: Vec<LoginOption>,
    methods: Vec<PaymentOption>,
}

#[derive(Clone, Serialize, ToSchema)]
pub struct LoginOption {
    pub setup_only: bool,
    pub name: String,
    pub platform: Option<String>,
    pub registration: bool,
}

#[derive(Serialize, ToSchema)]
pub struct PaymentOption {
    product_id: String,
    product_revision: String,
    title: String,
    credit: Tender,
    bonus_minor: String,
    fee_bps: i32,
    timeout_minutes: i32,
    method: PaymentMethod,
    total: Tender,
}

pub struct Signup {
    pub invitation_required: bool,
    pub terms: Option<String>,
    pub terms_revision: Option<String>,
    pub turnstile_site_key: Option<String>,
    pub captcha: Option<registration::ChallengeProvider>,
}

pub struct Configured {
    pub signup: Option<Signup>,
    pub email_recovery: bool,
    pub providers: Vec<LoginOption>,
    pub products: Arc<commerce::products::Catalog>,
}

#[utoipa::path(get, path="/api/v2/public/integrations", operation_id="integrationOptions",
    tag="super::federation::options", responses((status=200,body=IntegrationOptions),(status="default",body=ErrorEnvelope)))]
pub async fn list<S: Products>(
    State((config, store)): State<(Option<Arc<Configured>>, S)>,
) -> Result<Json<IntegrationOptions>, Error> {
    let enabled = config.is_some();
    let signup = config.as_ref().and_then(|cfg| cfg.signup.as_ref());
    let mut methods = Vec::new();
    if let Some(config) = &config {
        for (offer, quote) in application::checkout::public_offers(&config.products, &store).await?
        {
            let credit = quote.credit_minor().ok_or(Error::Unavailable)?;
            methods.push(PaymentOption {
                product_id: quote.product_id,
                product_revision: quote.product_revision,
                title: quote.title,
                credit: Tender {
                    currency: "USD".into(),
                    minor_units: credit.to_string(),
                    scale: 2,
                },
                bonus_minor: quote.bonus_minor.to_string(),
                fee_bps: quote.fee_bps,
                timeout_minutes: quote.timeout_minutes,
                method: serde_json::from_value(serde_json::json!(offer.method))
                    .map_err(|_| Error::Unavailable)?,
                total: Tender {
                    currency: offer.price.currency.code().into(),
                    minor_units: offer.price.minor_units.to_string(),
                    scale: offer.price.scale,
                },
            });
        }
    }
    Ok(Json(IntegrationOptions {
        enabled,
        email_registration: signup.is_some(),
        invitation_required: signup.is_some_and(|signup| signup.invitation_required),
        registration_terms: signup.and_then(|signup| signup.terms.clone()),
        terms_revision: signup.and_then(|signup| signup.terms_revision.clone()),
        turnstile_site_key: signup.and_then(|signup| signup.turnstile_site_key.clone()),
        captcha: signup
            .and_then(|signup| signup.captcha.clone())
            .map(Into::into),
        email_recovery: config.as_ref().is_some_and(|cfg| cfg.email_recovery),
        providers: config
            .as_ref()
            .map(|cfg| cfg.providers.clone())
            .unwrap_or_default(),
        methods,
    }))
}

pub fn routes<S: Products>(config: Option<Arc<Configured>>, store: S) -> Router {
    Router::new().route(
        "/public/integrations",
        get(list::<S>).with_state((config, store)),
    )
}
