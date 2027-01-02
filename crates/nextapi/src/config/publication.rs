use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PublicationInput {
    pub admin_only: bool,
    pub contact: Option<String>,
    pub icon: Option<String>,
    pub documents: Vec<DocumentInput>,
    pub public_groups: Vec<i64>,
    pub login_terms: Option<String>,
    pub external_group: Option<i64>,
    pub first_binding_group: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentInput {
    #[serde(default)]
    id: String,
    #[serde(default, deserialize_with = "image")]
    png: Option<std::sync::Arc<[u8]>>,
    #[serde(default)]
    #[serde(rename = "has_image")]
    _has_image: bool,
    title: String,
    body: String,
    published: bool,
}

fn image<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<std::sync::Arc<[u8]>>, D::Error> {
    let encoded = String::deserialize(d)?;
    STANDARD
        .decode(encoded)
        .ok()
        .and_then(providers::images::clean_png)
        .map(|bytes| Some(bytes.into()))
        .ok_or_else(|| serde::de::Error::custom("invalid document PNG"))
}

impl PublicationInput {
    pub fn load(self) -> Result<(application::site::Publication, ExternalGroups), &'static str> {
        if !self.valid() {
            return Err("invalid public content");
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut documents = Vec::with_capacity(self.documents.len());
        for doc in self.documents {
            let id = if doc.id.is_empty() {
                hex::encode(digest(&doc.title))
            } else {
                doc.id
            };
            if id.len() > 64
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                || !ids.insert(id.clone())
            {
                return Err("invalid public content");
            }
            documents.push(application::site::Document {
                id,
                png: doc.png,
                title: doc.title,
                body: doc.body,
                published: doc.published,
            });
        }
        let login_revision = self.login_terms.as_ref().map(|s| hex::encode(digest(s)));
        Ok((
            application::site::Publication {
                admin_only: self.admin_only,
                contact: self.contact,
                icon: self.icon,
                documents,
                public_groups: self
                    .public_groups
                    .into_iter()
                    .map(TryInto::try_into)
                    .collect::<Result<_, _>>()
                    .map_err(|_| "invalid public content")?,
                login_terms: self.login_terms,
                login_revision,
            }
            .for_visitors(),
            ExternalGroups {
                registration: self.external_group,
                first_binding: self.first_binding_group,
            },
        ))
    }

    fn valid(&self) -> bool {
        self.login_terms
            .as_deref()
            .is_none_or(|s| !s.trim().is_empty() && s.len() <= 32768)
            && self
                .contact
                .as_deref()
                .is_none_or(|s| s.len() <= 256 && !s.chars().any(char::is_control))
            && self.icon.as_deref().is_none_or(|s| {
                s.len() <= 512 && s.starts_with("https://") && reqwest::Url::parse(s).is_ok()
            })
            && self.documents.len() <= 32
            && self.documents.iter().all(|d| {
                !d.title.trim().is_empty() && d.title.len() <= 128 && d.body.len() <= 32768
            })
            && self.public_groups.len() <= 64
    }
}

pub struct ExternalGroups {
    pub registration: Option<i64>,
    pub first_binding: Option<i64>,
}

fn digest(value: &str) -> impl AsRef<[u8]> {
    use sha2::{Digest, Sha256};
    Sha256::digest(value.as_bytes())
}
