//! Only public provider names and purchasable offers leave the server.
use crate::http::{
    common::*,
    dto::{self, ErrorCode, ErrorEnvelope},
};
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct IntegrationOptions {
    enabled: bool,
    email_registration: bool,
    invitation_required: bool,
    registration_terms: Option<String>,
    terms_revision: Option<String>,
    turnstile_site_key: Option<String>,
    captcha: Option<crate::mail::challenge::Widget>,
    email_recovery: bool,
    providers: Vec<LoginOption>,
    methods: Vec<PaymentOption>,
}

#[derive(Serialize, ToSchema)]
pub struct LoginOption {
    setup_only: bool,
    name: String,
    platform: Option<String>,
    registration: bool,
}

#[derive(Serialize, ToSchema)]
pub struct PaymentOption {
    product_id: String,
    product_revision: String,
    title: String,
    credit: dto::Tender,
    bonus_minor: String,
    fee_bps: i32,
    timeout_minutes: i32,
    method: dto::PaymentMethod,
    total: dto::Tender,
}

#[utoipa::path(get,path="/api/v2/public/integrations",operation_id="integrationOptions",
    responses((status=200,body=IntegrationOptions),(status="default",body=ErrorEnvelope)))]
pub async fn list(
    State(integrations): State<crate::integrations::Configured>,
    State(payments): State<storage::PgPayments>,
) -> Result<Json<IntegrationOptions>> {
    let mut providers = Vec::new();
    let mut methods = Vec::new();
    if let Some(config) = integrations.as_ref() {
        for (name, provider) in config.upstream.oauth.iter() {
            if provider.direct() || config.publication.admin_only && provider.upstream().is_none() {
                continue;
            }
            providers.push(LoginOption {
                setup_only: provider.setup_only(),
                name: name.clone(),
                platform: provider.upstream().map(String::from),
                registration: provider.registration()
                    && !(provider.social()
                        && config.email.as_ref().is_some_and(|m| {
                            !m.config.registration_open
                                || m.config.require_invitation
                                || m.challenge_required()
                                || m.config.registration_terms.is_some()
                        })),
            })
        }
        let publications = payments.publications().await?;
        let mut published = std::collections::BTreeSet::new();
        let enabled = !config.rails.is_empty() && payments.billing_enabled().await?;
        for rail in config
            .rails
            .iter()
            .filter(|r| enabled && r.instance.accepts_new)
        {
            let Some(p) = crate::http::control::products::offer(rail, &publications) else {
                continue;
            };
            if !published.insert((rail.method, &rail.product.id)) {
                continue;
            }
            methods.push(PaymentOption {
                product_id: p.product_id,
                product_revision: p.product_revision,
                title: p.title.clone(),
                credit: dto::Tender {
                    currency: "USD".into(),
                    minor_units: (p.principal_minor + p.bonus_minor).to_string(),
                    scale: 2,
                },
                bonus_minor: p.bonus_minor.to_string(),
                fee_bps: p.fee_bps,
                timeout_minutes: p.timeout_minutes,
                method: serde_json::from_value(serde_json::json!(rail.method))
                    .map_err(|_| ErrorCode::Unavailable)?,
                total: dto::Tender {
                    currency: rail.price.currency.code().into(),
                    minor_units: rail.price.minor_units.to_string(),
                    scale: rail.price.scale,
                },
            })
        }
    }
    let mailer = integrations
        .as_ref()
        .filter(|i| !i.publication.admin_only)
        .and_then(|i| i.email.as_ref())
        .filter(|m| m.config.registration_open);
    Ok(Json(IntegrationOptions {
        invitation_required: mailer.is_some_and(|m| m.config.require_invitation),
        registration_terms: mailer.and_then(|m| m.config.registration_terms.clone()),
        terms_revision: mailer.and_then(|m| m.terms_revision()),
        captcha: mailer.and_then(|m| m.captcha.as_ref()).map(|c| c.widget()),
        turnstile_site_key: mailer
            .and_then(|m| m.config.turnstile.as_ref())
            .map(|t| t.site_key.clone()),
        enabled: integrations.as_ref().is_some(),
        email_registration: mailer.is_some(),
        email_recovery: integrations.as_ref().is_some_and(|i| i.email.is_some()),
        providers,
        methods,
    }))
}
