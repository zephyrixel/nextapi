use super::*;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Site,
    Identity,
    Mail,
    Gateway,
    Billing,
    Operations,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum SettingValue {
    Text(String),
    Flag(bool),
    Count(u32),
    List(Vec<String>),
    Money(Money),
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Setting {
    Value { name: String, value: SettingValue },
    Configured { name: String, configured: bool },
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SettingsView {
    pub section: Section,
    pub revision: String,
    pub fields: Vec<Setting>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingChange {
    pub name: String,
    pub change: NullableEdit<SettingValue>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsPatch {
    pub fields: Vec<SettingChange>,
}
