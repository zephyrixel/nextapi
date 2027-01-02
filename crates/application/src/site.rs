use core_types::GroupId;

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
    pub public_groups: Vec<GroupId>,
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

pub fn valid_terms(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 32768
}

impl Publication {
    pub fn validate(&self) -> Result<(), &'static str> {
        let mut ids = std::collections::BTreeSet::new();
        let valid = self.login_terms.as_deref().is_none_or(valid_terms)
            && self
                .contact
                .as_deref()
                .is_none_or(|s| s.len() <= 256 && !s.chars().any(char::is_control))
            && self.icon.as_deref().is_none_or(|s| {
                s.len() <= 512 && s.starts_with("https://") && url::Url::parse(s).is_ok()
            })
            && self.documents.len() <= 32
            && self.documents.iter().all(|d| {
                !d.title.trim().is_empty()
                    && d.title.len() <= 128
                    && d.body.len() <= 32768
                    && (1..=64).contains(&d.id.len())
                    && d.id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                    && ids.insert(&d.id)
            })
            && self.public_groups.len() <= 64;
        valid.then_some(()).ok_or("invalid public content")
    }

    pub fn revision(&self) -> Option<String> {
        self.login_revision.clone()
    }

    /// Project once at deployment load. Documents and their image routes
    /// always see the same set. Login terms apply even on an admin-only site.
    pub fn for_visitors(mut self) -> Self {
        if access::site::visible(self.admin_only, false) {
            self.documents.retain(|doc| doc.published);
        } else {
            self.documents.clear();
            self.public_groups.clear();
            self.contact = None;
            self.icon = None;
        }
        self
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

/// The public price list is the intersection of visible groups, published meters and callable routes.
pub fn visible_prices(
    rows: Vec<PublicPrice>,
    mut available: impl FnMut(&PublicPrice, &'static str) -> bool,
) -> Result<Vec<PublicPrice>, crate::write::Failure> {
    let mut prices = Vec::new();
    for row in rows {
        let meter =
            ledger::MeterSpec::named(&row.dimension).ok_or(crate::write::Failure::Invalid)?;
        if gateway::meter::CallOperation::NAMED
            .iter()
            .any(|&(op, operation)| {
                op != "live" && gateway::meter::spec(operation) == meter && available(&row, op)
            })
        {
            prices.push(row);
        }
    }
    Ok(prices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_content_and_attachments_share_visibility_without_hiding_terms() {
        for admin_only in [true, false] {
            let documents = [true, false].map(|published| Document {
                id: format!("synthetic-{published}"),
                png: Some(vec![0].into()),
                title: "Synthetic document".into(),
                body: String::new(),
                published,
            });
            let site = Publication {
                admin_only,
                documents: documents.into(),
                contact: Some("synthetic".into()),
                icon: Some("https://example.invalid/icon".into()),
                public_groups: vec![GroupId::try_from(1_i64).unwrap()],
                login_terms: Some("Synthetic terms".into()),
                login_revision: Some("synthetic-revision".into()),
            }
            .for_visitors();
            assert_eq!(site.documents.len(), usize::from(!admin_only));
            assert!(site.documents.iter().all(|doc| doc.published));
            assert_eq!(site.public_groups.is_empty(), admin_only);
            assert_eq!(site.contact.is_none(), admin_only);
            assert_eq!(site.icon.is_none(), admin_only);
            assert!(site.login_terms.is_some());
            assert!(site.login_revision.is_some());
        }
    }
}
