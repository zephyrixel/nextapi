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
    pub from: String,
    pub to: String,
    pub limit: Money,
    pub used: Money,
    pub held: Money,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Subscription {
    pub id: String,
    pub group_id: String,
    pub valid_until: String,
    pub timezone: String,
    pub windows: Vec<SubscriptionWindow>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Review {
    pub id: String,
    pub call_id: String,
    pub reason: String,
    pub created_at: String,
    pub status: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ReviewDecision {
    pub decision: String,
    pub evidence_ids: Vec<String>,
    pub reason: String,
}
