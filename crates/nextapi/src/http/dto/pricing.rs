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
pub struct PriceCreate {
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
