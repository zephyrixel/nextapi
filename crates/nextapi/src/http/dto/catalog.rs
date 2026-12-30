use super::*;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Capability {
    /// The default alias is always billed as the listed model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_alias: Option<String>,
    pub platform: String,
    pub access_mode: String,
    pub operation: String,
    pub protocols: Vec<String>,
    pub transports: Vec<String>,
    pub models: Vec<String>,
    pub limits: Vec<CapabilityLimit>,
    pub required_fields: Vec<String>,
    pub optional_fields: Vec<String>,
    pub billable: bool,
    pub exclusions: Vec<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CapabilityLimit {
    pub dimension: String,
    pub unit: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CapabilityCatalog {
    pub revision: String,
    pub entries: Vec<Capability>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct GroupCreate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    pub name: String,
    pub models: Vec<String>,
    pub member_ids: Vec<String>,
    pub mixed: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub adapters: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub display_upstream: Vec<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct GroupView {
    pub platform: String,
    pub id: String,
    pub name: String,
    pub models: Vec<String>,
    pub mixed: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub adapters: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub display_upstream: Vec<String>,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountCreate {
    pub name: String,
    pub platform: String,
    pub access_mode: String,
    pub group_ids: Vec<String>,
    pub proxy_id: Option<String>,
    pub capacity: u32,
    pub parent_id: Option<String>,
    pub cost_multiplier: String,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AccountView {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub access_mode: String,
    pub group_ids: Vec<String>,
    pub proxy_id: Option<String>,
    pub capacity: u32,
    pub capacity_id: String,
    pub quota_dimension: String,
    pub parent_id: Option<String>,
    pub cost_multiplier: Option<String>,
    pub configured: bool,
    pub enabled: bool,
    pub revision: String,
}

patch! {
    AccountPatch {
        name: String,
        group_ids: Vec<String>,
        proxy_id: NullableEdit<String>,
        capacity: u32,
        enabled: bool,
        cost_multiplier: String,
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SelectedItem {
    pub id: String,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Selection {
    Explicit {
        items: Vec<SelectedItem>,
    },
    Snapshot {
        snapshot: String,
        exclude: Vec<String>,
    },
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchPreviewRequest {
    pub selection: Selection,
    pub changes: AccountPatch,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BatchPreview {
    pub snapshot: String,
    pub revision: String,
    pub affected: u32,
    pub expires_at: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchCommand {
    pub snapshot: String,
    pub revision: String,
    pub changes: AccountPatch,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BatchResult {
    pub id: String,
    pub status: String,
    #[schema(required = true)]
    pub code: Option<String>,
    #[schema(required = true)]
    pub revision: Option<String>,
}
