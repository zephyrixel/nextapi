use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    media: bool,
    team: Option<String>,
    free_calls: Option<i32>,
    #[serde(default)]
    reset: bool,
}

pub async fn policy(
    State(grok): State<storage::PgGrok>,
    Admin(_): Admin,
    Path(id): Path<i64>,
) -> Result<Json<Value>> {
    let p = grok.grok_policy(id).await?;
    Ok(Json(
        json!({"media":p.media,"team":p.team,"free_calls":p.free_calls,"used":p.used,"reset_at":p.reset_at}),
    ))
}

pub async fn set_policy(
    State(grok): State<storage::PgGrok>,
    Admin(actor): Admin,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(p): Json<Policy>,
) -> Result<StatusCode> {
    if p.free_calls.is_some_and(|n| n < 0)
        || p.team
            .as_deref()
            .is_some_and(|t| t.is_empty() || t.trim() != t || t.len() > 128)
    {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = authenticated_write(&actor, &headers, Some(id), &p)?;
    grok.set_grok_policy(cmd, id, p.media, p.team.map(digest), p.free_calls, p.reset)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
