use crate::http::Operation;
use application::write::AuthenticatedWrite;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::get,
};
use core_types::GroupId;
use ledger::pricing::tariff::{self, Replacement};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::http::{
    error::{Error, ErrorEnvelope},
    session::Admin,
    write,
};

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Period {
    layer: String,
    zone: String,
    weekdays: bool,
    start_minute: i32,
    end_minute: i32,
    factor: String,
}

impl From<tariff::Period> for Period {
    fn from(period: tariff::Period) -> Self {
        Self {
            layer: period.layer,
            zone: period.zone,
            weekdays: period.weekdays,
            start_minute: period.start_minute,
            end_minute: period.end_minute,
            factor: period.factor,
        }
    }
}

impl From<Period> for tariff::Period {
    fn from(period: Period) -> Self {
        Self {
            layer: period.layer,
            zone: period.zone,
            weekdays: period.weekdays,
            start_minute: period.start_minute,
            end_minute: period.end_minute,
            factor: period.factor,
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Tariff {
    revision: String,
    usage_only: bool,
    enforce_grant_window: bool,
    periods: Vec<Period>,
}

impl From<tariff::Tariff> for Tariff {
    fn from(value: tariff::Tariff) -> Self {
        Self {
            revision: value.revision.unwrap_or_default().to_string(),
            usage_only: value.usage_only,
            enforce_grant_window: value.enforce_grant_window,
            periods: value.periods.into_iter().map(Into::into).collect(),
        }
    }
}

type Read = Operation<GroupId, tariff::Tariff>;
type Write = Operation<(AuthenticatedWrite, GroupId, String, Replacement), i64>;
pub fn routes(read: Read, write: Write) -> Router {
    Router::new().route(
        "/admin/groups/{id}/tariff",
        get(tariff)
            .with_state(read)
            .merge(axum::routing::put(change_tariff).with_state(write)),
    )
}

#[utoipa::path(get,path="/api/v2/admin/groups/{id}/tariff",operation_id="getTariff",params(("id"=String,Path)),
 responses((status=200,body=Tariff),(status="default",body=ErrorEnvelope)))]
pub async fn tariff(
    State(read): State<Read>,
    Admin(_): Admin,
    Path(group): Path<String>,
) -> Result<Json<Tariff>, Error> {
    let group = write::id(&group)?
        .try_into()
        .map_err(|_| Error::InvalidInput)?;
    Ok(Json(read(group).await?.into()))
}

#[utoipa::path(put,path="/api/v2/admin/groups/{id}/tariff",operation_id="saveTariff",params(("id"=String,Path),("Idempotency-Key"=String,Header)),request_body=Tariff,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn change_tariff(
    State(save): State<Write>,
    Admin(actor): Admin,
    Path(group): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Tariff>,
) -> Result<Json<String>, Error> {
    let group: GroupId = write::id(&group)?
        .try_into()
        .map_err(|_| Error::InvalidInput)?;
    let meta = write::metadata(&headers, Some(group.get()), &body)?;
    let policy = Replacement::checked(
        body.usage_only,
        body.enforce_grant_window,
        body.periods.into_iter().map(Into::into).collect(),
    )
    .map_err(|_| Error::InvalidInput)?;
    let revision = save((
        AuthenticatedWrite::new(&actor, meta),
        group,
        body.revision,
        policy,
    ))
    .await?;
    Ok(Json(revision.to_string()))
}

#[derive(Serialize)]
pub struct UsageTariff {
    #[serde(flatten)]
    tariff: Tariff,
    factor: String,
}

impl UsageTariff {
    pub fn new(tariff: tariff::Tariff, factor: String) -> Self {
        Self {
            tariff: tariff.into(),
            factor,
        }
    }
}
