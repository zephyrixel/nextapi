use super::ListQuery;
use crate::http::common::*;
use crate::http::dto::*;
use gateway::chat::{Proof, Usage};
use storage::read::{Call, Filter};

#[utoipa::path(
    get, path = "/api/v2/usage", operation_id = "listUsage",
    params(ListQuery),
    responses(
        (status = 200, body = Page<CallView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_usage(
    State(app): State<Services>,
    User(actor): User,
    Query(mut q): Query<ListQuery>,
) -> Result<Json<Page<CallView>>> {
    let limit = q.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ErrorCode::InvalidInput);
    }
    let cursor = q.cursor.take();
    let fingerprint = hex::encode(digest(
        serde_json::to_vec(&(actor.id, actor.revision, &q)).map_err(|_| ErrorCode::InvalidInput)?,
    ));
    let (as_of, before) = if let Some(value) = cursor {
        let parts: Vec<_> = value.split('|').collect();
        let [scope, watermark, time, row] = parts.as_slice() else {
            return Err(ErrorCode::InvalidInput);
        };
        if *scope != fingerprint {
            return Err(ErrorCode::InvalidInput);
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
    let mut rows = app.store.usage(actor.id, None, filter).await?;
    let as_of = as_of.to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
    let next_cursor = if rows.len() > limit as usize {
        rows.pop();
        rows.last().map(|r| {
            format!(
                "{fingerprint}|{as_of}|{}|{}",
                r.created_at.to_rfc3339(),
                r.id
            )
        })
    } else {
        None
    };
    Ok(Json(Page {
        items: rows.into_iter().map(view).collect(),
        as_of,
        next_cursor,
    }))
}

#[utoipa::path(
    get, path = "/api/v2/calls/{id}", operation_id = "getCall",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = CallView),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_call(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<CallView>> {
    let call = app
        .store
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
        .ok_or(ErrorCode::NotFound)?;
    Ok(Json(view(call)))
}

#[utoipa::path(
    get, path = "/api/v2/subscriptions", operation_id = "listSubscriptions",
    params(ListQuery),
    responses(
        (status = 200, body = Page<Subscription>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_subscriptions(
    State(app): State<Services>,
    User(actor): User,
) -> Result<Json<Page<Subscription>>> {
    let windows = app.store.subscriptions(actor.id).await?;
    let mut plans = std::collections::BTreeMap::new();
    for w in windows {
        let plan = plans.entry(w.id).or_insert_with(|| Subscription {
            id: w.id.to_string(),
            group_id: w.group_id.to_string(),
            valid_until: w.valid_until.to_rfc3339(),
            timezone: w.timezone,
            windows: Vec::new(),
        });
        plan.windows.push(SubscriptionWindow {
            dimension: w.dimension,
            from: w.starts_at.to_rfc3339(),
            to: w.ends_at.to_rfc3339(),
            limit: money(w.ceiling),
            used: money(w.used),
            held: money(w.held),
        });
    }
    Ok(page(plans.into_values()))
}

#[utoipa::path(
    get, path = "/api/v2/admin/calls/{id}", operation_id = "diagnoseCall",
    params(("id" = String, Path)),
    responses(
        (status = 200, body = Diagnostic),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn diagnose_call(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<Json<Diagnostic>> {
    actor.require("read_reviews")?;
    let d = app.store.diagnostic(&actor, id).await?;
    let stages = d
        .attempts
        .iter()
        .map(|a| Stage {
            name: format!("attempt_{}", a.ordinal),
            duration_ms: a.duration_ms as u32,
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
        })
        .collect();
    let exclusions = d
        .excluded
        .into_iter()
        .map(|id| Exclusion {
            account_id: id.to_string(),
            reason: "disabled_or_zero_capacity".into(),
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
    get, path = "/api/v2/admin/reviews", operation_id = "listReviews",
    params(ListQuery),
    responses(
        (status = 200, body = Page<Review>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_reviews(
    State(app): State<Services>,
    User(actor): User,
) -> Result<Json<Page<Review>>> {
    actor.require("read_reviews")?;
    Ok(page(
        app.store.reviews(&actor).await?.into_iter().map(review),
    ))
}

#[utoipa::path(
    post, path = "/api/v2/admin/reviews/{id}/resolve", operation_id = "resolveReview",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header)),
    request_body = ReviewDecision,
    responses(
        (status = 200, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn resolve_review(
    State(app): State<Services>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<ReviewDecision>,
) -> Result<Json<Reference>> {
    actor.require("review")?;
    let cmd = command(actor.id, &headers, "review", Some(id), &body)?;
    if body.evidence_ids.is_empty()
        || body.evidence_ids.iter().any(|e| e.trim().is_empty())
        || body.reason.trim().is_empty()
    {
        return Err(ErrorCode::InvalidInput);
    }
    let proof = match (body.decision.as_str(), body.units) {
        ("not_accepted", None) if body.input_units.is_none() => Proof::Rejected,
        ("complete", Some(total)) if body.input_units.is_none_or(|input| input <= total) => {
            Proof::Complete(Usage {
                cached_input: None,
                tier: None,
                total,
                input: body.input_units,
            })
        }
        _ => return Err(ErrorCode::InvalidInput),
    };
    let evidence = serde_json::to_string(&(body.evidence_ids, body.reason))
        .map_err(|_| ErrorCode::InvalidInput)?;
    if let Some(account) = app
        .store
        .resolve(cmd, actor.revision, proof, evidence)
        .await?
    {
        app.waiting.wake(account).await;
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
                        unit: "token".into(),
                        dimension: dimension.into(),
                        value: value.to_string(),
                    })
                    .collect();
            }
            vec![MeterValue {
                unit: if row.dimension == "images" {
                    "image"
                } else {
                    "token"
                }
                .into(),
                dimension: row.dimension,
                value: n.to_string(),
            }]
        }),
        amount: row.amount,
        currency: "USD".into(),
        created_at: row.created_at.to_rfc3339(),
    }
}
fn review(row: storage::read::Review) -> Review {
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
