use super::*;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Site {
    pub title: String,
    pub registration_open: bool,
    pub supported_locales: Vec<String>,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Me {
    pub id: String,
    pub display_name: String,
    pub groups: Vec<String>,
    pub actions: Vec<String>,
    pub authority_revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SessionRequest {
    pub flow_id: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum SessionResult {
    Challenge { flow_id: String },
    Verify { flow_id: String },
    CompleteProfile { flow_id: String },
    Bind { flow_id: String },
    Authenticated { user: Me },
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct KeyView {
    pub id: String,
    pub label: String,
    pub group_ids: Vec<String>,
    pub expires_at: Option<String>,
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
