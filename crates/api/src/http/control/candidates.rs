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
pub async fn candidates<S: application::profiles::Candidates>(
    State(candidates): State<S>,
    User(actor): User,
    Query(q): Query<MatchQuery>,
) -> Result<Json<Vec<ScopedCandidate>>> {
    Ok(Json(
        candidates
            .scoped(
                &actor,
                write::id(&q.group_id)?
                    .try_into()
                    .map_err(|_| Error::InvalidInput)?,
                write::text(q.model)?,
            )
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
    ))
}

pub fn routes<S: application::profiles::Candidates>(store: S) -> Router {
    Router::new().route("/admin/candidates", get(candidates::<S>).with_state(store))
}
