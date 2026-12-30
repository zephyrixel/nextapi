use super::*;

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

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HardLimit {
    pub scope_kind: String,
    pub scope_id: String,
    pub period: String,
    pub ceiling: Money,
}
