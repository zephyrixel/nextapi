use super::*;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Site {
    pub title: String,
    pub registration_open: bool,
    pub supported_locales: Vec<String>,
    pub revision: String,
}

#[cfg(test)]
pub use api::http::control::sessions::Action;
pub use api::http::control::sessions::SessionResult;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct KeyView {
    pub id: String,
    pub label: String,
    pub group_ids: Vec<String>,
    pub expires_at: Option<String>,
    /// Allowed IPv4/IPv6 hosts or networks, up to 64. Empty permits any source.
    pub address_policy: Vec<String>,
    pub quota: Option<Money>,
    pub active: bool,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct KeyCreated {
    pub identity: KeyView,
    /// Omitted on replay. Never part of a list or detail response.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyCreate {
    pub label: String,
    pub group_ids: Vec<String>,
    pub expires_at: Option<String>,
    /// Allowed IPv4/IPv6 hosts or networks, up to 64. Empty permits any source.
    pub address_policy: Vec<String>,
    pub quota: Option<Money>,
}

patch! {
    KeyPatch {
        expires_at: NullableEdit<String>,
        quota: NullableEdit<Money>,
        label: String,
        group_ids: Vec<String>,
        active: bool,
        address_policy: Vec<String>,
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Delegation {
    pub actions: Vec<String>,
    /// Required only for batch scheduling. Include every affected group.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batch_group_ids: Vec<String>,
    /// Required for delegated review access, independently of scheduling groups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_group_ids: Vec<String>,
    /// Merchant instances for delegated order reads and refund approvals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order_instance_ids: Vec<String>,
    /// Wallet owners for reconciliation, including personal quota windows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reconciliation_owner_ids: Vec<String>,
    /// Delegated settings access requires explicit site, billing or gateway sections.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setting_sections: Vec<String>,
}
