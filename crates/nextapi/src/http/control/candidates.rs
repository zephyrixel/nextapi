use crate::http::{common::*, dto::ErrorEnvelope};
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

impl From<storage::pg::profiles::ScopedCandidate> for ScopedCandidate {
    fn from(row: storage::pg::profiles::ScopedCandidate) -> Self {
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
    State(candidates): State<storage::PgCandidates>,
    User(actor): User,
    Query(q): Query<MatchQuery>,
) -> Result<Json<Vec<ScopedCandidate>>> {
    Ok(Json(
        candidates
            .scoped_candidates(&actor, typed_id(&q.group_id)?, text(q.model)?)
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
    ))
}
