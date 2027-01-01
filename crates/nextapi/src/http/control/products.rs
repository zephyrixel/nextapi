//! A published offer can change the bonus, not the rail's settlement currency or tender.
use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use commerce::{PaymentRail, Publication, Quote};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProductChange {
    method: String,
    product_id: String,
    revision: Option<String>,
    title: String,
    bonus_minor: String,
    enabled: bool,
}

#[utoipa::path(put,path="/api/v2/admin/products",operation_id="publishProduct",request_body=ProductChange,
 params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn publish(
    State(integrations): State<crate::integrations::Configured>,
    State(payments): State<storage::PgPayments>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<ProductChange>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &h, "publish_product", None, &body)?;
    let rail = integrations
        .as_ref()
        .and_then(|c| {
            c.rails.iter().find(|r| {
                r.method == body.method && r.product.id == body.product_id && r.instance.accepts_new
            })
        })
        .ok_or(ErrorCode::InvalidInput)?;
    let bonus_minor = body
        .bonus_minor
        .parse::<i64>()
        .ok()
        .filter(|v| (0..=rail.product.principal_minor).contains(v))
        .ok_or(ErrorCode::InvalidInput)?;
    if body.title.trim().is_empty()
        || body.title.chars().any(char::is_control)
        || body.title.len() > 96
    {
        return Err(ErrorCode::InvalidInput);
    }
    payments
        .publish_product(
            cmd,
            Publication {
                method: body.method,
                product: body.product_id,
                base_revision: rail.product_revision.clone(),
                revision: body
                    .revision
                    .as_deref()
                    .map(id)
                    .transpose()?
                    .unwrap_or_default(),
                title: body.title,
                bonus_minor,
                enabled: body.enabled,
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/v2/admin/products",operation_id="listProducts",
 responses((status=200,body=[ProductChange]),(status="default",body=ErrorEnvelope)))]
pub async fn list(
    State(integrations): State<crate::integrations::Configured>,
    State(payments): State<storage::PgPayments>,
    Admin(_): Admin,
) -> Result<Json<Vec<ProductChange>>> {
    let config = integrations.as_ref().ok_or(ErrorCode::Unsatisfied)?;
    let publications = payments.publications().await?;
    let mut products = std::collections::BTreeMap::new();
    for r in config.rails.iter().filter(|r| r.instance.accepts_new) {
        let p = publications
            .iter()
            .find(|p| p.method == r.method && p.product == r.product.id);
        products.insert(
            (r.method, &r.product.id),
            ProductChange {
                method: r.method.into(),
                product_id: r.product.id.clone(),
                revision: p.map(|o| o.revision.to_string()),
                title: p.map_or_else(|| r.product.title.clone(), |o| o.title.clone()),
                bonus_minor: p
                    .map_or(r.product.bonus_minor, |o| o.bonus_minor)
                    .to_string(),
                enabled: p.is_none_or(|o| o.applies_to(&r.product_revision)),
            },
        );
    }
    Ok(Json(products.into_values().collect()))
}

pub(crate) fn offer(rail: &payments::Rail, publications: &[Publication]) -> Option<Quote> {
    if !rail.instance.accepts_new {
        return None;
    }
    let publication = publications
        .iter()
        .find(|p| p.method == rail.method && p.product == rail.product.id);
    rail.quote().published(publication)
}
