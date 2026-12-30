use crate::http::common::*;
use crate::http::dto::*;
use gateway::chat::Usage;

#[utoipa::path(
    post, path = "/api/v2/admin/prices", operation_id = "createPrice",
    params(("Idempotency-Key" = String, Header)),
    request_body = PriceCreate,
    responses(
        (status = 201, body = Reference),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_price(
    State(app): State<Services>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<PriceCreate>,
) -> Result<(StatusCode, Json<Reference>)> {
    if !matches!(body.model_basis, ModelBasis::Requested)
        || !matches!(
            (body.dimension.as_str(), body.unit.as_str()),
            ("total_tokens", "token") | ("images", "image")
        )
        || !matches!(
            body.source.as_str(),
            "explicit" | "channel" | "catalog" | "approved"
        )
        || (body.output_unit_price.is_some()
            && (body.dimension != "total_tokens" || !body.steps.is_empty()))
        || (body.cached_input_unit_price.is_some() && body.output_unit_price.is_none())
        || (body.flex_multiplier.is_some() && body.dimension != "total_tokens")
        || body.price.currency != "USD"
        || body.timezone != "UTC"
        || body.tier.is_some()
        || body.steps.len() > 32
        || body.multipliers.len() > 8
        || body.units_from != "0"
        || body.units_to.is_some()
    {
        return Err(ErrorCode::Unsatisfied);
    }
    let cmd = command(actor.id, &headers, "create_price", None, &body)?;
    for rate in std::iter::once(&body.price.amount).chain(&body.output_unit_price) {
        if ledger::charge::usd(rate)
            .map_err(|_| ErrorCode::InvalidInput)?
            .atoms()
            <= 0
        {
            return Err(ErrorCode::InvalidInput);
        }
    }
    if let Some(value) = &body.cached_input_unit_price {
        let cached = ledger::charge::usd(value).map_err(|_| ErrorCode::InvalidInput)?;
        let ordinary =
            ledger::charge::usd(&body.price.amount).map_err(|_| ErrorCode::InvalidInput)?;
        if cached.atoms() <= 0 || cached.atoms() > ordinary.atoms() {
            return Err(ErrorCode::InvalidInput);
        }
    }
    if let Some(value) = &body.flex_multiplier {
        let factor = ledger::charge::usd(value).map_err(|_| ErrorCode::InvalidInput)?;
        if factor.atoms() <= 0 || factor.atoms() > 10_i128.pow(core_types::Amount::SCALE as u32) {
            return Err(ErrorCode::InvalidInput);
        }
    }
    let mut steps = Vec::with_capacity(body.steps.len());
    let mut previous = 0;
    for step in body.steps {
        let start = id(&step.units_from)?;
        if start <= previous
            || start > i64::from(u32::MAX)
            || ledger::charge::usd(&step.unit_price)
                .map_err(|_| ErrorCode::InvalidInput)?
                .atoms()
                <= 0
        {
            return Err(ErrorCode::InvalidInput);
        }
        previous = start;
        steps.push(storage::pg::catalog::PriceStep {
            units_from: start,
            unit_price: step.unit_price,
        });
    }
    let rate = storage::pg::catalog::Rate {
        steps,
        unit: body.price.amount,
        output_unit: body.output_unit_price,
        cached_unit: body.cached_input_unit_price,
        flex_multiplier: body.flex_multiplier,
        denominator: id(&body.denominator)?,
        factors: body.multipliers,
    };
    if rate
        .maximum(if body.dimension == "images" { 1 } else { 30 })?
        .atoms()
        <= 0
    {
        return Err(ErrorCode::InvalidInput);
    }
    let price = storage::pg::catalog::Price {
        group: id(&body.group_id)?,
        model: text(body.model)?,
        rate,
        source: body.source,
        dimension: body.dimension,
        from: instant(&body.from)?,
        to: instant(&body.to)?,
    };
    let id = app
        .store
        .add_price(cmd, actor.revision, price)
        .await?
        .to_string();
    Ok((
        StatusCode::CREATED,
        Json(Reference {
            id: id.clone(),
            revision: id,
        }),
    ))
}

#[utoipa::path(
    post, path = "/api/v2/admin/routes/preview", operation_id = "previewRoute",
    request_body = PreviewRequest,
    responses(
        (status = 200, body = Preview),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn preview_route(
    State(app): State<Services>,
    Admin(_): Admin,
    Json(body): Json<PreviewRequest>,
) -> Result<Json<Preview>> {
    preview(app, body).await
}

#[utoipa::path(
    post, path = "/api/v2/admin/prices/preview", operation_id = "previewPrice",
    request_body = PreviewRequest,
    responses(
        (status = 200, body = Preview),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn preview_price(
    State(app): State<Services>,
    Admin(_): Admin,
    Json(body): Json<PreviewRequest>,
) -> Result<Json<Preview>> {
    preview(app, body).await
}

async fn preview(app: Services, body: PreviewRequest) -> Result<Json<Preview>> {
    let images = body.operation == "images";
    let profile = super::catalog::profiles(&body.operation)?
        .iter()
        .find(|p| p.transports.contains(&body.transport.as_str()))
        .ok_or(ErrorCode::Unsatisfied)?;
    if body.required_features.iter().any(|feature| {
        feature != "tools"
            || !profile
                .optional
                .iter()
                .any(|path| path.rsplit('.').next() == Some("tools"))
    }) {
        return Err(ErrorCode::Unsatisfied);
    }
    let mut c = app
        .store
        .catalog_for(
            id(&body.group_id)?,
            &body.model,
            body.at.as_deref().map(instant).transpose()?,
            if images {
                ledger::Dimension::ImageCount
            } else {
                ledger::Dimension::TotalTokens
            },
        )
        .await?;
    let route = app
        .deployment
        .route(c.route.platform.as_str(), &body.model, &body.operation)
        .ok_or(ErrorCode::Unsatisfied)?;
    route.select(&mut c);
    let upstream = route.model(&body.model).to_owned();
    let candidates = c
        .selection
        .candidates
        .into_iter()
        .enumerate()
        .map(|(i, a)| Candidate {
            account_id: a.get().to_string(),
            rank: i as u32 + 1,
            platform: c.route.platform.as_str().into(),
            upstream_model: upstream.clone(),
            factors: vec!["utilization".into(), "id".into()],
        })
        .collect();
    let exclusions = c
        .selection
        .excluded
        .into_iter()
        .map(|a| Exclusion {
            account_id: a.get().to_string(),
            reason: "ineligible_account".into(),
        })
        .collect();
    if body.service_tier.is_some() && (images || body.meter.is_none()) {
        return Err(ErrorCode::Unsatisfied);
    }
    let tier = body
        .service_tier
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|_| ErrorCode::InvalidInput)?;
    let count = |m: &MeterValue| m.value.parse::<u32>().map_err(|_| ErrorCode::InvalidInput);
    if body.cached_input_tokens.is_some() && !matches!(body.meter.as_deref(), Some([_, _])) {
        return Err(ErrorCode::Unsatisfied);
    }
    let usage = match body.meter.as_deref() {
        None => None,
        Some([m])
            if (images && m.dimension == "images" && m.unit == "image")
                || (!images
                    && c.rate.output_unit.is_none()
                    && m.dimension == "total_tokens"
                    && m.unit == "token") =>
        {
            Some(Usage {
                tier,
                total: count(m)?,
                input: None,
                cached_input: None,
            })
        }
        Some([a, b]) if !images && a.unit == "token" && b.unit == "token" => {
            let (input, output) = match (a.dimension.as_str(), b.dimension.as_str()) {
                ("input_tokens", "output_tokens") => (count(a)?, count(b)?),
                ("output_tokens", "input_tokens") => (count(b)?, count(a)?),
                _ => return Err(ErrorCode::Unsatisfied),
            };
            Some(Usage {
                tier,
                total: input.checked_add(output).ok_or(ErrorCode::InvalidInput)?,
                input: Some(input),
                cached_input: body.cached_input_tokens,
            })
        }
        _ => return Err(ErrorCode::Unsatisfied),
    };
    let amount = match usage {
        Some(usage) => Some(c.rate.charge(usage)?),
        None if c.rate.output_unit.is_none() => Some(c.rate.maximum(1)?),
        None => None,
    };
    Ok(Json(Preview {
        revision: c.route.revision.to_string(),
        matched_rule: c.route.route_id.get().to_string(),
        pricing_source: c.route.price_id.get().to_string(),
        public_model: body.model.clone(),
        channel_model: upstream,
        candidates,
        exclusions,
        price: amount.map(|a| money(storage::pg::numeric(&a).to_string())),
        profit: None,
    }))
}
