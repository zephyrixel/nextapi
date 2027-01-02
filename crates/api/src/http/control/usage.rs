use crate::http::shared::usage::*;
use crate::http::{
    Operation,
    control::pricing::Exclusion,
    dto::{Money, Reference, usd_money as money},
    error::{Error, ErrorEnvelope},
    page::{ListQuery, Page},
    session::User,
    write::{self},
};
use application::{
    catalog::WakeAccount,
    usage::{Read, Resolution, Resolve},
    write::AuthenticatedWrite,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{get, post},
};
use gateway::usage::{Filter, Review as RowReview};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AttemptView {
    pub id: String,
    pub account_id: String,
    pub sequence: u32,
    pub acceptance: String,
    pub cost: Option<Money>,
    pub cause: Option<String>,
    pub first_output_ms: Option<i64>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Stage {
    pub name: String,
    pub duration_ms: u32,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Diagnostic {
    pub call: CallView,
    pub attempts: Vec<AttemptView>,
    pub matched_rule: String,
    pub exclusions: Vec<Exclusion>,
    pub stages: Vec<Stage>,
    pub review: Option<Review>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Review {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed_cached_input: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed_tier: Option<String>,
    pub confirmed_units: Option<i64>,
    pub confirmed_input: Option<i64>,
    pub requires_input: bool,
    pub id: String,
    pub call_id: String,
    pub reason: String,
    pub created_at: String,
    pub status: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewDecision {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_units: Option<u32>,
    pub units: Option<u32>,
    pub decision: String,
    pub evidence_ids: Vec<String>,
    pub reason: String,
}

#[utoipa::path(
    get, path = "/api/v2/usage", operation_id = "listUsage", tag = "usage",
    params(ListQuery),
    responses(
        (status = 200, body = Page<CallView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_usage<S: Read>(
    State(usage): State<S>,
    User(actor): User,
    Query(q): Query<ListQuery>,
) -> Result<Json<Page<CallView>>> {
    Ok(Json(usage_page(&usage, &actor, q).await?))
}

#[utoipa::path(
    get, path = "/api/v2/calls/{id}", operation_id = "getCall", tag = "usage",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = CallView),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_call<S: Read>(
    State(usage): State<S>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<CallView>> {
    let call = usage
        .usage(
            actor.id,
            Some(id),
            Filter {
                limit: 1,
                ..Filter::default()
            },
        )
        .await?
        .pop()
        .ok_or(Error::NotFound)?;
    Ok(Json(view(call)))
}

#[utoipa::path(
    get, path = "/api/v2/admin/calls/{id}", operation_id = "diagnoseCall", tag = "usage",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = Diagnostic),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn diagnose_call<S: Read>(
    State(usage): State<S>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<Diagnostic>> {
    actor
        .require("read_reviews")
        .map_err(|_| Error::Forbidden)?;
    let d = usage.diagnostic(&actor, id).await?;
    let stages = d
        .attempts
        .iter()
        .filter_map(|a| {
            Some(Stage {
                name: format!("attempt_{}", a.ordinal),
                duration_ms: u32::try_from(a.duration_ms?).ok()?,
            })
        })
        .collect();
    let attempts = d
        .attempts
        .into_iter()
        .map(|a| AttemptView {
            id: a.id.to_string(),
            account_id: a.account_id.to_string(),
            sequence: a.ordinal as u32,
            acceptance: a.acceptance,
            cost: a.cost.map(money),
            cause: a.cause,
            first_output_ms: a.first_output_ms,
        })
        .collect();
    let exclusions = d
        .excluded
        .into_iter()
        .map(|id| Exclusion {
            account_id: id.to_string(),
            reason: "ineligible_account".into(),
        })
        .collect();
    Ok(Json(Diagnostic {
        call: view(d.call),
        attempts,
        stages,
        matched_rule: d.route.to_string(),
        exclusions,
        review: d.review.map(review),
    }))
}

#[utoipa::path(
    get, path = "/api/v2/admin/reviews", operation_id = "listReviews", tag = "usage",
    params(ListQuery),
    responses(
        (status = 200, body = Page<Review>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_reviews<S: Read>(
    State(usage): State<S>,
    User(actor): User,
    Query(mut q): Query<ListQuery>,
) -> Result<Json<Page<Review>>> {
    actor
        .require("read_reviews")
        .map_err(|_| Error::Forbidden)?;
    let snapshot = q.snapshot("reviews", actor.id, actor.revision)?;
    let rows = usage.reviews(&actor, call_filter(q, &snapshot)?).await?;
    Ok(Json(snapshot.page(rows.into_iter().map(review), |row| {
        format!("{}|{}", row.created_at, row.id)
    })))
}

#[utoipa::path(
    post, path = "/api/v2/admin/reviews/{id}/resolve", operation_id = "resolveReview", tag = "usage",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header)),
    request_body = ReviewDecision,
    responses(
        (status = 200, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn resolve_review(
    State((review, waiting)): State<(Operation<Resolve, Option<i64>>, WakeAccount)>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<ReviewDecision>,
) -> Result<Json<Reference>> {
    actor.require("review")?;
    let meta = write::metadata(&headers, Some(id), &body)?;
    Resolution::checked(
        &body.decision,
        body.units,
        body.input_units,
        body.evidence_ids,
        body.reason,
    )?
    .apply(
        &*review,
        &waiting,
        AuthenticatedWrite::new(&actor, meta),
        id,
    )
    .await?;
    Ok(Json(Reference {
        id: id.to_string(),
        revision: "2".into(),
    }))
}

fn review(row: RowReview) -> Review {
    Review {
        id: row.call_id.to_string(),
        call_id: row.call_id.to_string(),
        reason: row.reason,
        confirmed_units: row.confirmed_units,
        confirmed_input: row.confirmed_input,
        confirmed_cached_input: row.confirmed_cached_input,
        confirmed_tier: row.confirmed_tier,
        requires_input: row.requires_input,
        created_at: row.created_at.to_rfc3339(),
        status: if row.resolved { "resolved" } else { "open" }.into(),
    }
}

pub fn routes<S: Read>(
    usage: S,
    review: Operation<Resolve, Option<i64>>,
    wake: WakeAccount,
) -> Router {
    Router::new()
        .route("/usage", get(list_usage::<S>).with_state(usage.clone()))
        .route("/calls/{id}", get(get_call::<S>).with_state(usage.clone()))
        .route(
            "/admin/calls/{id}",
            get(diagnose_call::<S>).with_state(usage.clone()),
        )
        .route("/admin/reviews", get(list_reviews::<S>).with_state(usage))
        .route(
            "/admin/reviews/{id}/resolve",
            post(resolve_review).with_state((review, wake)),
        )
}
