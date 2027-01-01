//! Local, opt-in history. Only validated provider output can supply signed blocks.
//! The quote check pins the provider account even if routing changes between turns.
use super::*;
use wire::history::Compact;

pub async fn compact(
    State((engine, gate)): State<(crate::invoke::Driver, InvocationAccess)>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Compact>,
) -> Result<Response> {
    let previous = id(&body.previous_response_id)?;
    run(engine, gate, headers, material, body.input(previous)).await
}
