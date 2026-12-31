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
    if !matches!(
        body.model_basis,
        ModelBasis::Requested | ModelBasis::Upstream | ModelBasis::Channel | ModelBasis::Response
    ) || !matches!(
        (body.dimension.as_str(), body.unit.as_str()),
        ("total_tokens" | "video_tokens", "token")
            | ("images", "image")
            | ("cache_storage", "token_second")
            | ("search_success", "request")
            | ("speech", "character")
            | ("audio" | "video" | "realtime_audio", "millisecond")
            | (
                "video_480p" | "video_720p" | "video_1080p" | "realtime",
                "second"
            )
    ) || !matches!(
        body.source.as_str(),
        "explicit" | "channel" | "catalog" | "approved"
    ) || (body.output_unit_price.is_some()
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
        steps.push(ledger::PriceStep {
            units_from: start,
            unit_price: step.unit_price,
        });
    }
    let rate = ledger::Rate {
        steps,
        unit: body.price.amount,
        output_unit: body.output_unit_price,
        cached_unit: body.cached_input_unit_price,
        flex_multiplier: body.flex_multiplier,
        denominator: id(&body.denominator)?,
        factors: body.multipliers,
    };
    if rate
        .maximum(match body.dimension.as_str() {
            "images" | "search_success" => 1,
            "cache_storage" => 3600,
            _ => 30,
        })
        .map_err(|_| ErrorCode::InvalidInput)?
        .atoms()
        <= 0
    {
        return Err(ErrorCode::InvalidInput);
    }
    // Bind the mapped name at publication. A later configuration change
    // invalidates that quote instead of charging an unrelated model.
    let (basis, basis_name) = match body.model_basis {
        ModelBasis::Requested => ("requested", None),
        ModelBasis::Channel | ModelBasis::Upstream | ModelBasis::Response => {
            let group = app
                .store
                .groups(Some(id(&body.group_id)?))
                .await?
                .pop()
                .ok_or(ErrorCode::NotFound)?;
            let name = app
                .integrations()
                .and_then(|c| {
                    c.oauth
                        .values()
                        .filter(|p| {
                            p.upstream()
                                == Some(
                                    group
                                        .adapters
                                        .iter()
                                        .find(|(m, _)| m == &body.model)
                                        .map_or(&group.platform, |(_, p)| p),
                                )
                        })
                        .find_map(|p| p.models().get(&body.model))
                })
                .ok_or(ErrorCode::Unsatisfied)?;
            (
                if matches!(body.model_basis, ModelBasis::Response) {
                    if body.dimension != "total_tokens"
                        || !matches!(group.platform.as_str(), "openai" | "claude")
                    {
                        return Err(ErrorCode::Unsatisfied);
                    }
                    "response"
                } else if matches!(body.model_basis, ModelBasis::Channel) {
                    "channel"
                } else {
                    "upstream"
                },
                Some(name.upstream.clone()),
            )
        }
        _ => return Err(ErrorCode::Unsatisfied),
    };
    let price = storage::pg::catalog::Price {
        basis,
        basis_name,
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
    let (dimension, name, unit) = super::catalog::meter(&body.operation);
    let scalar = dimension != ledger::Dimension::TotalTokens;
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
            dimension,
        )
        .await?;
    let routes = app.deployment.resolve(&mut c, &body.operation, false)?;
    let matched =
        storage::pg::routing::matching(&c.rules, &c.route.model, &body.operation).map(|r| {
            format!(
                "{} {} {} ({})",
                r.endpoint,
                if r.prefix { "prefix" } else { "exact" },
                r.pattern,
                r.priority
            )
        });
    let (time_factor, usage_only) = app
        .store
        .time_price(
            id(&body.group_id)?,
            body.at.as_deref().map(instant).transpose()?,
        )
        .await?;
    c.apply_margin(&time_factor)?;
    let cost_factor = c
        .selection
        .candidates
        .first()
        .and_then(|id| c.costs.get(id))
        .map(ToString::to_string);
    let selected = |id| routes.iter().find(|r| r.accepts(c.provider(id)));
    let upstream = c
        .selection
        .candidates
        .first()
        .and_then(|a| selected(*a))
        .or(routes.first())
        .ok_or(ErrorCode::Unsatisfied)?
        .model(&c.route.model)
        .to_owned();
    let candidates = c
        .selection
        .candidates
        .iter()
        .copied()
        .enumerate()
        .map(|(i, a)| Candidate {
            account_id: a.get().to_string(),
            rank: i as u32 + 1,
            platform: c
                .provider(a)
                .and_then(|p| app.integrations()?.oauth.get(p)?.upstream())
                .unwrap_or(c.route.platform.as_str())
                .into(),
            upstream_model: selected(a)
                .map_or(upstream.as_str(), |r| r.model(&c.route.model))
                .to_owned(),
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
    if body.service_tier.is_some() && (scalar || body.meter.is_none()) {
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
            if (scalar && m.dimension == name && m.unit == unit)
                || (!scalar
                    && c.rate.output_unit.is_none()
                    && m.dimension == "total_tokens"
                    && m.unit == "token") =>
        {
            Some(Usage {
                tier,
                total: count(m)?,
                input: None,
                cache_written: None,
                cached_input: None,
            })
        }
        Some([a, b]) if !scalar && a.unit == "token" && b.unit == "token" => {
            let (input, output) = match (a.dimension.as_str(), b.dimension.as_str()) {
                ("input_tokens", "output_tokens") => (count(a)?, count(b)?),
                ("output_tokens", "input_tokens") => (count(b)?, count(a)?),
                _ => return Err(ErrorCode::Unsatisfied),
            };
            Some(Usage {
                tier,
                total: input.checked_add(output).ok_or(ErrorCode::InvalidInput)?,
                input: Some(input),
                cache_written: None,
                cached_input: body.cached_input_tokens,
            })
        }
        _ => return Err(ErrorCode::Unsatisfied),
    };
    let mut customer_rate = c.rate.clone();
    customer_rate.factors.push(time_factor);
    let amount = if usage_only {
        Some(ledger::charge::usd("0").map_err(|_| ErrorCode::InvalidInput)?)
    } else {
        match usage {
            Some(usage) => Some(
                customer_rate
                    .charge(ledger::Usage {
                        tier: usage.tier.map(|tier| tier.as_str().to_owned()),
                        total: usage.total,
                        input: usage.input,
                        cached_input: usage.cached_input,
                        cache_written: usage.cache_written,
                    })
                    .map_err(|_| ErrorCode::InvalidInput)?,
            ),
            None if c.rate.output_unit.is_none() => Some(
                customer_rate
                    .maximum(1)
                    .map_err(|_| ErrorCode::InvalidInput)?,
            ),
            None => None,
        }
    };
    let profit = if let (Some(amount), Some(factor)) = (&amount, cost_factor) {
        let mut costs = c.rate.clone();
        costs.factors.push(factor);
        let cost = match usage {
            Some(u) => costs
                .charge(ledger::Usage {
                    tier: u.tier.map(|tier| tier.as_str().to_owned()),
                    total: u.total,
                    input: u.input,
                    cached_input: u.cached_input,
                    cache_written: u.cache_written,
                })
                .map_err(|_| ErrorCode::InvalidInput)?,
            None => costs.maximum(1).map_err(|_| ErrorCode::InvalidInput)?,
        };
        let margin = core_types::Amount::from_atoms(
            amount.currency().clone(),
            amount.atoms() - cost.atoms(),
        )
        .map_err(|_| ErrorCode::InvalidInput)?;
        Some(money(storage::pg::numeric(&margin).to_string()))
    } else {
        None
    };
    Ok(Json(Preview {
        model_basis: c.basis,
        revision: c.route.revision.to_string(),
        matched_rule: matched.unwrap_or_else(|| c.route.route_id.get().to_string()),
        pricing_source: c.route.price_id.get().to_string(),
        public_model: c.route.model.clone(),
        channel_model: upstream,
        candidates,
        exclusions,
        price: amount.map(|a| money(storage::pg::numeric(&a).to_string())),
        profit,
    }))
}
