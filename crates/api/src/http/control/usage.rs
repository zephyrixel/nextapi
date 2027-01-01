use crate::http::{
    control::pricing::Exclusion,
    dto::{MeterValue, Money, Reference, parse_instant},
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{User, digest},
    write::{self, id},
};
use application::usage::{Read, Resolve};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{get, post},
};
use gateway::usage::{Call, Filter, Review as RowReview};
use serde::{Deserialize, Serialize};
use std::future::Future;
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(serde::Deserialize, serde::Serialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    pub cursor: Option<String>,
    pub limit: Option<u32>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub group_id: Option<String>,
    pub model: Option<String>,
    pub status: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Unsent,
    HeadersOnly,
    Bound,
    Ended,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BillingStatus {
    Unreserved,
    Held,
    Settled,
    Released,
    Review,
    HandedOff,
    Unknown,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CallView {
    /// Included in input_tokens. Absent when the provider did not attest a cache read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    pub id: String,
    pub model: String,
    pub delivery: Delivery,
    pub billing_status: BillingStatus,
    #[schema(required = true)]
    pub units: Option<Vec<MeterValue>>,
    #[schema(required = true)]
    pub amount: Option<String>,
    pub currency: String,
    pub created_at: String,
}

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

pub async fn usage_page(
    usage: &impl Read,
    actor: &access::Actor,
    mut q: ListQuery,
) -> Result<Page<CallView>> {
    let limit = q.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(Error::InvalidInput);
    }
    let cursor = q.cursor.take();
    let fingerprint = hex::encode(digest(
        serde_json::to_vec(&(actor.id, actor.revision, &q)).map_err(|_| Error::InvalidInput)?,
    ));
    let (as_of, before) = if let Some(value) = cursor {
        let parts: Vec<_> = value.split('|').collect();
        let [scope, watermark, time, row] = parts.as_slice() else {
            return Err(Error::InvalidInput);
        };
        if *scope != fingerprint {
            return Err(Error::InvalidInput);
        }
        (instant(watermark)?, Some((instant(time)?, id(row)?)))
    } else {
        (chrono::Utc::now(), None)
    };
    let filter = Filter {
        from: q.from.as_deref().map(instant).transpose()?,
        until: Some(
            q.to.as_deref()
                .map(instant)
                .transpose()?
                .unwrap_or(as_of)
                .min(as_of),
        ),
        group: q.group_id.as_deref().map(id).transpose()?,
        state: q.status,
        model: q.model,
        before,
        limit: i64::from(limit) + 1,
    };
    let rows = usage.usage(actor.id, None, filter).await?;
    let as_of = as_of.to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
    let mut page = Page::with_cursor(rows.into_iter(), limit as usize, |row| {
        format!(
            "{fingerprint}|{as_of}|{}|{}",
            row.created_at.to_rfc3339(),
            row.id
        )
    });
    let items = std::mem::take(&mut page.items)
        .into_iter()
        .map(view)
        .collect();
    Ok(Page {
        items,
        as_of,
        next_cursor: page.next_cursor,
    })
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
) -> Result<Json<Page<Review>>> {
    actor
        .require("read_reviews")
        .map_err(|_| Error::Forbidden)?;
    Ok(Json(
        usage
            .reviews(&actor)
            .await?
            .into_iter()
            .map(review)
            .collect(),
    ))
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
pub async fn resolve_review<S: Resolve, F, Fut>(
    State((review, waiting)): State<(S, F)>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<ReviewDecision>,
) -> Result<Json<Reference>>
where
    F: Fn(i64) -> Fut + Send + Sync,
    Fut: Future<Output = ()> + Send,
{
    actor.require("review").map_err(|_| Error::Forbidden)?;
    let meta = write::metadata(&headers, Some(id), &body)?;
    if !gateway::usage::review_evidence(&body.evidence_ids, &body.reason) {
        return Err(Error::InvalidInput);
    }
    let proof = gateway::usage::review_proof(&body.decision, body.units, body.input_units)
        .ok_or(Error::InvalidInput)?;
    let evidence = serde_json::to_string(&(body.evidence_ids, body.reason))
        .map_err(|_| Error::InvalidInput)?;
    if let Some(account) = review.resolve(&actor, meta, id, proof, evidence).await? {
        waiting(account).await;
    }
    Ok(Json(Reference {
        id: id.to_string(),
        revision: "2".into(),
    }))
}

fn view(row: Call) -> CallView {
    let billing_status = match row.state.as_str() {
        "settled" => BillingStatus::Settled,
        "review" => BillingStatus::Review,
        "released" => BillingStatus::Released,
        _ => BillingStatus::Held,
    };
    let delivery = if row.ended {
        Delivery::Ended
    } else if row.bound {
        Delivery::Bound
    } else {
        Delivery::Unsent
    };
    CallView {
        service_tier: row.service_tier,
        cached_input_tokens: row.cached_input,
        id: row.id.to_string(),
        model: row.model,
        delivery,
        billing_status,
        units: row.units.map(|n| {
            if let Some(input) = row.input_units {
                return [("input_tokens", input), ("output_tokens", n - input)]
                    .into_iter()
                    .map(|(dimension, value)| MeterValue {
                        unit: row.meter.unit().as_str().into(),
                        dimension: dimension.into(),
                        value: value.to_string(),
                    })
                    .collect();
            }
            vec![MeterValue {
                unit: row.meter.unit().as_str().into(),
                dimension: row.meter.name().into(),
                value: n.to_string(),
            }]
        }),
        amount: row.amount,
        currency: "USD".into(),
        created_at: row.created_at.to_rfc3339(),
    }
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

fn instant(value: &str) -> Result<chrono::DateTime<chrono::Utc>> {
    parse_instant(value)?;
    value.parse().map_err(|_| Error::InvalidInput)
}

fn money(amount: String) -> Money {
    Money {
        amount,
        currency: "USD".into(),
    }
}

pub fn routes<S, R, F, Fut>(usage: S, review: R, wake: F) -> Router
where
    S: Read,
    R: Resolve,
    F: Fn(i64) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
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
            post(resolve_review::<R, F, Fut>).with_state((review, wake)),
        )
}
