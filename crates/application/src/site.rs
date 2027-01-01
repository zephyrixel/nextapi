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

#[derive(Default)]
pub struct Publication {
    pub admin_only: bool,
    pub contact: Option<String>,
    pub icon: Option<String>,
    pub documents: Vec<Document>,
    pub public_groups: Vec<i64>,
    pub login_terms: Option<String>,
    pub login_revision: Option<String>,
}

pub struct Document {
    pub id: String,
    pub png: Option<std::sync::Arc<[u8]>>,
    pub title: String,
    pub body: String,
    pub published: bool,
}

impl Publication {
    pub fn revision(&self) -> Option<String> {
        self.login_revision.clone()
    }

    pub fn check(&self, revision: Option<&str>) -> Result<(), crate::write::Failure> {
        check_terms(self.login_revision.as_deref(), revision)
    }

    pub fn published(&self) -> impl Iterator<Item = &Document> {
        self.documents
            .iter()
            .filter(|document| access::site::visible(self.admin_only, false) && document.published)
    }

    pub fn public_groups(&self) -> Result<Vec<GroupId>, core_types::IdError> {
        public_groups(self.admin_only, &self.public_groups)
    }
}

pub fn check_terms(
    expected: Option<&str>,
    presented: Option<&str>,
) -> Result<(), crate::write::Failure> {
    if expected != presented {
        return Err(crate::write::Failure::Invalid);
    }
    Ok(())
}

pub struct PublicPrice {
    pub group_id: GroupId,
    pub platform: String,
    pub model: String,
    pub dimension: String,
    pub price: String,
    pub denominator: String,
    pub output: Option<String>,
    pub cached: Option<String>,
}

pub struct PublicSite {
    pub title: String,
    pub revision: i64,
}

pub fn registration_open(admin_only: bool, email_registration_open: bool) -> bool {
    access::site::visible(admin_only, false) && email_registration_open
}

pub trait PublicSiteStore: Clone + Send + Sync + 'static {
    fn public_site(
        &self,
    ) -> impl std::future::Future<Output = Result<PublicSite, crate::write::Failure>> + Send;
}
