use crate::http::{common::*, dto::ErrorEnvelope};

use storage::pg::tariffs::Tariff;
#[utoipa::path(get,path="/api/v2/admin/groups/{id}/tariff",operation_id="getTariff",params(("id"=String,Path)),
 responses((status=200,body=Tariff),(status="default",body=ErrorEnvelope)))]
pub async fn tariff(
    State(tariffs): State<storage::PgTariffs>,
    Admin(_): Admin,
    Path(group): Path<String>,
) -> Result<Json<Tariff>> {
    Ok(Json(tariffs.tariff(typed_id(&group)?).await?))
}
#[utoipa::path(put,path="/api/v2/admin/groups/{id}/tariff",operation_id="saveTariff",params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=Tariff,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn change_tariff(
    State(pricing): State<storage::PgPricing>,
    Admin(actor): Admin,
    Path(group): Path<String>,
    h: HeaderMap,
    Json(body): Json<Tariff>,
) -> Result<Json<String>> {
    let group: core_types::GroupId = typed_id(&group)?;
    let cmd = authenticated_write(&actor, &h, Some(group.get()), &body)?;
    Ok(Json(
        pricing.save_tariff(cmd, group, body).await?.to_string(),
    ))
}
