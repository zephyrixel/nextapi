use crate::http::{
    error::{Error, ErrorEnvelope},
    session::User,
    write,
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};

type Result<T> = std::result::Result<T, Error>;

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

#[derive(Serialize, ToSchema)]
pub struct ScopedCandidate {
    account_id: String,
    platform: String,
    proxy: Option<String>,
    active: i64,
    ceiling: i32,
}

impl From<application::profiles::ScopedCandidate> for ScopedCandidate {
    fn from(row: application::profiles::ScopedCandidate) -> Self {
        Self {
            account_id: row.account_id.to_string(),
            platform: row.platform,
            proxy: row.proxy,
            active: row.active,
            ceiling: row.ceiling,
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
pub struct MatchQuery {
    group_id: String,
    model: String,
}

#[utoipa::path(get,path="/api/v2/admin/candidates",operation_id="scopedCandidates",params(MatchQuery),
 responses((status=200,body=[ScopedCandidate]),(status="default",body=ErrorEnvelope)))]
pub async fn candidates(
    State(candidates): State<Candidates>,
    User(actor): User,
    Query(q): Query<MatchQuery>,
) -> Result<Json<Vec<ScopedCandidate>>> {
    Ok(Json(
        candidates((
            actor,
            write::id(&q.group_id)?
                .try_into()
                .map_err(|_| Error::InvalidInput)?,
            write::text(q.model)?,
        ))
        .await?
        .into_iter()
        .map(Into::into)
        .collect(),
    ))
}

type Candidates = crate::http::Operation<
    (access::Actor, core_types::GroupId, String),
    Vec<application::profiles::ScopedCandidate>,
>;

pub fn routes(store: Candidates) -> Router {
    Router::new().route("/admin/candidates", get(candidates).with_state(store))
}
