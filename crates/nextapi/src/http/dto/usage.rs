use super::*;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MeterValue {
    pub dimension: String,
    pub unit: String,
    pub value: String,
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
pub struct SubscriptionWindow {
    pub dimension: String,
    pub from: String,
    pub to: String,
    pub limit: Money,
    pub used: Money,
    pub held: Money,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Subscription {
    pub user_id: String,
    pub revision: String,
    pub revoked: bool,
    pub id: String,
    pub group_id: String,
    pub valid_until: String,
    pub timezone: String,
    pub windows: Vec<SubscriptionWindow>,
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

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SubscriptionRequest {
    pub user_id: String,
    pub group_id: String,
    pub days: i32,
    pub timezone: String,
    pub daily: Money,
    pub weekly: Option<Money>,
    pub monthly: Option<Money>,
}
#[derive(Serialize, Deserialize, ToSchema)]
pub struct BalanceCheck {
    pub owner_id: String,
    pub currency: String,
    pub booked: String,
    pub held: String,
    pub expected_booked: String,
    pub expected_held: String,
    pub matched: bool,
}

#[derive(Serialize, ToSchema)]
pub struct WindowCheck {
    pub id: String,
    pub scope: String,
    pub dimension: String,
    pub used: String,
    pub held: String,
    pub expected_used: String,
    pub expected_held: String,
    pub matched: bool,
}
#[derive(Serialize, ToSchema)]
pub struct Notice {
    pub id: String,
    pub call_id: String,
    pub kind: String,
    pub created_at: String,
}
