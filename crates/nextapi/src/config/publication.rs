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
        let mut documents = Vec::with_capacity(self.documents.len());
        for doc in self.documents {
            let id = if doc.id.is_empty() {
                revision(&doc.title)
            } else {
                doc.id
            };
            documents.push(application::site::Document {
                id,
                png: doc.png,
                title: doc.title,
                body: doc.body,
                published: doc.published,
            });
        }
        let login_revision = self.login_terms.as_deref().map(revision);
        let publication = application::site::Publication {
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
        };
        publication.validate()?;
        Ok((
            publication.for_visitors(),
            ExternalGroups {
                registration: self.external_group,
                first_binding: self.first_binding_group,
            },
        ))
    }
}

pub struct ExternalGroups {
    pub registration: Option<i64>,
    pub first_binding: Option<i64>,
}

pub(super) fn revision(value: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(value.as_bytes()))
}
