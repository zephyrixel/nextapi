//! Local, opt-in history. Only validated provider output can supply signed blocks.
//! The quote check pins the provider account even if routing changes between turns.
use super::*;
use wire::history::Compact;

pub(super) async fn compact(
    State(calls): State<Calls>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Compact>,
) -> Result<Response> {
    let previous = id(&body.previous_response_id)?;
    run(calls, headers, material, body.input(previous)).await
}
