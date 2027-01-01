use crate::http::{
    error::{Error, ErrorEnvelope},
    session::Admin,
    write,
};
use application::checkout::Products;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use commerce::products::{Edit, Product};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;
type Configured = Option<Arc<[Product]>>;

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

#[utoipa::path(put,path="/api/v2/admin/products",operation_id="publishProduct", tag="products",request_body=ProductChange,
 params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn publish<S: Products>(
    State((configured, payments)): State<(Configured, S)>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(body): Json<ProductChange>,
) -> Result<StatusCode> {
    let cmd = write::authenticated(&actor, &h, None, &body)?;
    let product = configured
        .as_ref()
        .and_then(|products| {
            products
                .iter()
                .find(|p| p.method == body.method && p.id == body.product_id)
        })
        .ok_or(Error::InvalidInput)?;
    let bonus_minor = body.bonus_minor.parse().map_err(|_| Error::InvalidInput)?;
    let revision = body
        .revision
        .as_deref()
        .map(write::id)
        .transpose()?
        .unwrap_or_default();
    let publication = product
        .publication(Edit {
            method: body.method,
            product: body.product_id,
            revision,
            title: body.title,
            bonus_minor,
            enabled: body.enabled,
        })
        .ok_or(Error::InvalidInput)?;
    payments.publish_product(cmd, publication).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/v2/admin/products",operation_id="listProducts", tag="products",
 responses((status=200,body=[ProductChange]),(status="default",body=ErrorEnvelope)))]
pub async fn list<S: Products>(
    State((configured, payments)): State<(Configured, S)>,
    Admin(_): Admin,
) -> Result<Json<Vec<ProductChange>>> {
    let configured = configured.ok_or(Error::Unsatisfied)?;
    let publications = payments.publications().await?;
    let mut products = std::collections::BTreeMap::new();
    for product in configured.iter() {
        let p = commerce::products::publication(&publications, &product.method, &product.id);
        products.insert(
            (&product.method, &product.id),
            ProductChange {
                method: product.method.clone(),
                product_id: product.id.clone(),
                revision: p.map(|o| o.revision.to_string()),
                title: p.map_or_else(|| product.title.clone(), |o| o.title.clone()),
                bonus_minor: p.map_or(product.bonus_minor, |o| o.bonus_minor).to_string(),
                enabled: p.is_none_or(|o| o.applies_to(&product.base_revision)),
            },
        );
    }
    Ok(Json(products.into_values().collect()))
}

pub fn routes<S: Products>(configured: Configured, products: S) -> Router {
    Router::new().route(
        "/admin/products",
        get(list::<S>)
            .put(publish::<S>)
            .with_state((configured, products)),
    )
}
