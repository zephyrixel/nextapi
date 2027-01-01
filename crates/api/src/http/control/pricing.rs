use application::write::{AuthenticatedWrite, Failure};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use chrono::{DateTime, Utc};
use core_types::PriceId;
use gateway::pricing as operation;
use ledger::{MeterSpec, Rate};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::http::{
    dto::{MeterValue, Money, Reference, parse_instant},
    error::{Error, ErrorEnvelope},
    profiles,
    session::Admin,
    write,
};

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelBasis {
    Requested,
    Display,
    Channel,
    Upstream,
    Response,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PriceStep {
    pub units_from: String,
    pub unit_price: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PriceCreate {
    /// Optional token discount in (0, 1] for provider-confirmed Flex service.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flex_multiplier: Option<String>,
    /// With a separate output rate, price is the input rate. Shares currency, denominator and factors.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_unit_price: Option<String>,
    /// Optional price for cache reads within input. Cannot exceed the ordinary input price.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_input_unit_price: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<PriceStep>,
    pub model_basis: ModelBasis,
    pub dimension: String,
    pub tier: Option<String>,
    pub multipliers: Vec<String>,
    pub units_from: String,
    pub units_to: Option<String>,
    pub group_id: String,
    pub model: String,
    pub source: String,
    pub unit: String,
    pub price: Money,
    pub denominator: String,
    pub from: String,
    pub to: String,
    pub timezone: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct PreviewRequest {
    /// Hypothetical cached subset of input_tokens. Never added to the total.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u32>,
    /// Hypothetical delivered tier for this preview only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    pub group_id: String,
    pub operation: String,
    pub model: String,
    pub transport: String,
    pub required_features: Vec<String>,
    pub at: Option<String>,
    pub meter: Option<Vec<MeterValue>>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Candidate {
    pub account_id: String,
    pub rank: u32,
    pub platform: String,
    pub upstream_model: String,
    pub factors: Vec<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Exclusion {
    pub account_id: String,
    pub reason: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Preview {
    pub model_basis: String,
    pub revision: String,
    pub matched_rule: String,
    pub pricing_source: String,
    pub public_model: String,
    pub channel_model: String,
    pub candidates: Vec<Candidate>,
    pub exclusions: Vec<Exclusion>,
    pub price: Option<Money>,
    pub profit: Option<Money>,
}

pub fn routes<P, Publish, R, Read>(publish: P, read: R) -> Router
where
    P: Fn(AuthenticatedWrite, operation::Price) -> Publish + Clone + Send + Sync + 'static,
    Publish: Future<Output = Result<PriceId, Failure>> + Send + 'static,
    R: Fn(operation::PreviewRequest) -> Read + Clone + Send + Sync + 'static,
    Read: Future<Output = Result<operation::Preview, Failure>> + Send + 'static,
{
    Router::new()
        .merge(
            Router::new()
                .route("/admin/prices", post(create_price::<P, Publish>))
                .with_state(publish),
        )
        .route("/admin/routes/preview", post(preview_route::<R, Read>))
        .route("/admin/prices/preview", post(preview_price::<R, Read>))
        .with_state(read)
}

fn instant(value: &str) -> Result<DateTime<Utc>, Error> {
    let at = parse_instant(value)?;
    DateTime::from_timestamp_micros(at.as_micros()).ok_or(Error::InvalidInput)
}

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
pub async fn create_price<P, Publish>(
    State(publish): State<P>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Json(body): Json<PriceCreate>,
) -> Result<(StatusCode, Json<Reference>), Error>
where
    P: Fn(AuthenticatedWrite, operation::Price) -> Publish,
    Publish: Future<Output = Result<PriceId, Failure>>,
{
    let meter = MeterSpec::named(&body.dimension)
        .filter(|m| m.unit().as_str() == body.unit)
        .ok_or(Error::Unsatisfied)?;
    let basis = match body.model_basis {
        ModelBasis::Requested => operation::Basis::Requested,
        ModelBasis::Channel => operation::Basis::Channel,
        ModelBasis::Upstream => operation::Basis::Upstream,
        ModelBasis::Response => operation::Basis::Response,
        ModelBasis::Display => return Err(Error::Unsatisfied),
    };
    if !matches!(
        body.source.as_str(),
        "explicit" | "channel" | "catalog" | "approved"
    ) || !ledger::pricing::publication::supports_rate(
        meter,
        body.output_unit_price.is_some(),
        body.cached_input_unit_price.is_some(),
        body.flex_multiplier.is_some(),
        body.steps.len(),
        body.multipliers.len(),
    ) || body.price.currency != "USD"
        || body.timezone != "UTC"
        || body.tier.is_some()
        || body.units_from != "0"
        || body.units_to.is_some()
    {
        return Err(Error::Unsatisfied);
    }
    let meta = write::metadata(&headers, None, &body)?;
    let steps = body
        .steps
        .into_iter()
        .map(|step| {
            Ok(ledger::PriceStep {
                units_from: write::id(&step.units_from)?,
                unit_price: step.unit_price,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let rate = Rate {
        steps,
        unit: body.price.amount,
        output_unit: body.output_unit_price,
        cached_unit: body.cached_input_unit_price,
        flex_multiplier: body.flex_multiplier,
        denominator: write::id(&body.denominator)?,
        factors: body.multipliers,
    };
    ledger::pricing::publication::validate(&rate, meter).map_err(|_| Error::InvalidInput)?;
    let price = operation::Price {
        basis,
        group: write::id(&body.group_id)?
            .try_into()
            .map_err(|_| Error::InvalidInput)?,
        model: write::text(body.model)?,
        rate,
        source: body.source,
        meter,
        from: instant(&body.from)?,
        to: instant(&body.to)?,
    };
    let id = publish(AuthenticatedWrite::new(&actor, meta), price)
        .await?
        .get()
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
pub async fn preview_route<R, Read>(
    State(read): State<R>,
    Admin(_): Admin,
    Json(body): Json<PreviewRequest>,
) -> Result<Json<Preview>, Error>
where
    R: Fn(operation::PreviewRequest) -> Read,
    Read: Future<Output = Result<operation::Preview, Failure>>,
{
    preview(read, body).await
}

#[utoipa::path(
    post, path = "/api/v2/admin/prices/preview", operation_id = "previewPrice",
    request_body = PreviewRequest,
    responses(
        (status = 200, body = Preview),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn preview_price<R, Read>(
    State(read): State<R>,
    Admin(_): Admin,
    Json(body): Json<PreviewRequest>,
) -> Result<Json<Preview>, Error>
where
    R: Fn(operation::PreviewRequest) -> Read,
    Read: Future<Output = Result<operation::Preview, Failure>>,
{
    preview(read, body).await
}

async fn preview<R, Read>(read: R, body: PreviewRequest) -> Result<Json<Preview>, Error>
where
    R: Fn(operation::PreviewRequest) -> Read,
    Read: Future<Output = Result<operation::Preview, Failure>>,
{
    let call_operation = *inference::CallOperation::NAMED
        .iter()
        .find(|(name, _)| *name == body.operation)
        .ok_or(Error::Unsatisfied)?;
    let profile = profiles::profiles(&body.operation)
        .and_then(|profiles| {
            profiles
                .iter()
                .find(|p| p.transports.contains(&body.transport.as_str()))
        })
        .ok_or(Error::Unsatisfied)?;
    if body.required_features.iter().any(|feature| {
        feature != "tools"
            || !profile
                .optional
                .iter()
                .any(|path| path.rsplit('.').next() == Some("tools"))
    }) {
        return Err(Error::Unsatisfied);
    }
    let group = write::id(&body.group_id)?
        .try_into()
        .map_err(|_| Error::InvalidInput)?;
    let at = body.at.as_deref().map(instant).transpose()?;
    let usage = body.measurements(gateway::meter::spec(call_operation.1));
    let quote = read(operation::PreviewRequest {
        group,
        model: body.model,
        operation: call_operation,
        at,
        usage,
    })
    .await?;
    let matched_rule = quote.rule.map_or_else(
        || quote.route.to_string(),
        |rule| {
            format!(
                "{} {} {} ({})",
                rule.endpoint,
                if rule.prefix { "prefix" } else { "exact" },
                rule.pattern,
                rule.priority
            )
        },
    );
    Ok(Json(Preview {
        model_basis: quote.basis,
        revision: quote.revision.to_string(),
        matched_rule,
        pricing_source: quote.pricing_source.get().to_string(),
        public_model: quote.public_model,
        channel_model: quote.channel_model,
        candidates: quote
            .candidates
            .into_iter()
            .enumerate()
            .map(|(index, candidate)| Candidate {
                account_id: candidate.account.get().to_string(),
                rank: index as u32 + 1,
                platform: candidate.platform,
                upstream_model: candidate.upstream,
                factors: pool::selection::PREVIEW_FACTORS
                    .iter()
                    .map(|factor| (*factor).into())
                    .collect(),
            })
            .collect(),
        exclusions: quote
            .excluded
            .into_iter()
            .map(|account| Exclusion {
                account_id: account.get().to_string(),
                reason: "ineligible_account".into(),
            })
            .collect(),
        price: quote.price.as_ref().map(Money::from),
        profit: quote.profit.as_ref().map(Money::from),
    }))
}

impl PreviewRequest {
    fn measurements(&self, meter: MeterSpec) -> operation::PreviewUsage {
        use operation::Measurements::*;
        let unit = meter.unit().as_str();
        let count = |m: &MeterValue| m.value.parse().ok();
        let measurements = match self.meter.as_deref() {
            None => Omitted,
            Some([m]) if m.dimension == meter.name() && m.unit == unit => Total(count(m)),
            Some([a, b]) if a.unit == unit && b.unit == unit => {
                match (a.dimension.as_str(), b.dimension.as_str()) {
                    ("input_tokens", "output_tokens") => Split(count(a), count(b)),
                    ("output_tokens", "input_tokens") => Split(count(b), count(a)),
                    _ => Unsupported,
                }
            }
            _ => Unsupported,
        };
        operation::PreviewUsage {
            measurements,
            tier: self.service_tier.as_deref().map(str::parse).transpose(),
            cached_input: self.cached_input_tokens,
        }
    }
}
