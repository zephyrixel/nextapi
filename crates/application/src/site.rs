use core_types::GroupId;

pub fn public_groups(
    admin_only: bool,
    groups: &[i64],
) -> Result<Vec<GroupId>, core_types::IdError> {
    if !access::site::visible(admin_only, false) {
        return Ok(Vec::new());
    }
    groups.iter().copied().map(GroupId::try_from).collect()
}

pub enum Setting {
    Title,
    OrdersOpen,
    AdmissionOpen,
}

pub enum Edit<T> {
    Text(T),
    Flag(bool),
    Clear,
}

pub enum Value<T> {
    Text(T),
    Flag(bool),
}

impl Setting {
    pub fn key(&self) -> (&'static str, &'static str) {
        match self {
            Self::Title => ("site", "title"),
            Self::OrdersOpen => ("billing", "orders_open"),
            Self::AdmissionOpen => ("gateway", "admission_open"),
        }
    }

    pub fn apply(&self, edit: Edit<String>) -> Option<Value<String>> {
        match (self, edit) {
            (Self::Title, Edit::Text(title)) => Some(Value::Text(title)),
            (Self::Title, Edit::Clear) => Some(Value::Text("NextAPI".into())),
            (Self::OrdersOpen | Self::AdmissionOpen, Edit::Flag(enabled)) => {
                Some(Value::Flag(enabled))
            }
            _ => None,
        }
    }
}

pub struct Settings {
    pub revision: i64,
    pub title: Option<String>,
    pub enabled: Option<bool>,
}

pub trait SettingsStore: Clone + Send + Sync + 'static {
    fn read_settings(
        &self,
        section: &str,
        actor: &access::Actor,
    ) -> impl std::future::Future<Output = Result<Settings, crate::write::Failure>> + Send;

    fn configure(
        &self,
        actor: &access::Actor,
        write: crate::write::WriteMeta,
        section: &str,
        settings: Settings,
    ) -> impl std::future::Future<Output = Result<(), crate::write::Failure>> + Send;
}
