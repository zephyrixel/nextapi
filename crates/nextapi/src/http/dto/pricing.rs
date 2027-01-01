use super::*;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HardLimit {
    pub scope_kind: String,
    pub scope_id: String,
    pub period: String,
    pub ceiling: Money,
}
