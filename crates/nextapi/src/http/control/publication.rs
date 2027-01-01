use crate::http::{common::*, dto::ErrorCode};
use api::http::control::site::{self, PublicContent, PublicPrice};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Publication {
    pub admin_only: bool,
    pub contact: Option<String>,
    pub icon: Option<String>,
    pub documents: Vec<Document>,
    pub public_groups: Vec<i64>,
    pub login_terms: Option<String>,
    pub external_group: Option<i64>,
    pub first_binding_group: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    #[serde(default)]
    id: String,
    #[serde(default, deserialize_with = "image")]
    png: Option<std::sync::Arc<[u8]>>,
    #[serde(default)]
    has_image: bool,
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

impl Publication {
    pub fn prepare(&mut self) -> bool {
        let mut ids = std::collections::BTreeSet::new();
        for doc in &mut self.documents {
            if doc.id.is_empty() {
                doc.id = hex::encode(digest(&doc.title));
            }
            doc.has_image = doc.png.is_some();
            if doc.id.len() > 64
                || !doc
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                || !ids.insert(&doc.id)
            {
                return false;
            }
        }
        self.valid()
    }

    fn published(&self) -> impl Iterator<Item = &Document> {
        self.documents
            .iter()
            .filter(|d| access::site::visible(self.admin_only, false) && d.published)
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
            && self.public_groups.iter().all(|&g| g > 0)
    }
    pub fn revision(&self) -> Option<String> {
        self.login_terms.as_ref().map(|s| hex::encode(digest(s)))
    }
    pub fn check(&self, revision: Option<&str>) -> Result<()> {
        if self.revision().as_deref() != revision {
            return Err(ErrorCode::InvalidInput);
        }
        Ok(())
    }
}
pub fn routes(
    integrations: crate::integrations::Configured,
    members: storage::PgMembers,
    model_routes: crate::routing::ModelRoutes,
) -> axum::Router {
    site::routes(
        {
            let config = integrations.clone();
            move || {
                let config = config.clone();
                let members = members.clone();
                let model_routes = model_routes.clone();
                async move { content(&config, &members, &model_routes).await }
            }
        },
        move |id| {
            integrations
                .as_ref()
                .and_then(|c| c.publication.published().find(|doc| doc.id == id))
                .and_then(|doc| doc.png.clone())
        },
    )
}

async fn content(
    integrations: &crate::integrations::Configured,
    members: &storage::PgMembers,
    model_routes: &crate::routing::ModelRoutes,
) -> Result<PublicContent> {
    let limits = PublicContent {
        batch_limit: crate::http::images::MAX_IMAGES,
        prompt_bytes: crate::http::images::MAX_PROMPT_BYTES as u32,
        ..Default::default()
    };
    let Some(config) = integrations.as_ref() else {
        return Ok(limits);
    };
    let p = &config.publication;
    let mut public = PublicContent {
        admin_only: p.admin_only,
        login_terms: p.login_terms.clone(),
        login_revision: p.revision(),
        ..limits
    };
    if access::site::visible(p.admin_only, false) {
        public.contact = p.contact.clone();
        public.icon = p.icon.clone();
        public.documents = p
            .published()
            .map(|doc| site::Document {
                id: doc.id.clone(),
                has_image: doc.has_image,
                title: doc.title.clone(),
                body: doc.body.clone(),
                published: doc.published,
            })
            .collect();
        if !p.public_groups.is_empty() {
            let groups = application::site::public_groups(p.admin_only, &p.public_groups)?;
            for row in members.public_prices(&groups).await? {
                let meter =
                    ledger::MeterSpec::named(&row.dimension).ok_or(ErrorCode::InvalidInput)?;
                if !::inference::CallOperation::NAMED
                    .iter()
                    .any(|&(op, operation)| {
                        op != "live"
                            && gateway::meter::spec(operation) == meter
                            && model_routes
                                .route(row.group_id.get(), &row.platform, &row.model, op)
                                .is_some()
                    })
                {
                    continue;
                }
                public.prices.push(PublicPrice {
                    model: row.model,
                    platform: row.platform,
                    dimension: row.dimension,
                    price: row.price,
                    denominator: row.denominator,
                    output: row.output,
                    cached: row.cached,
                });
            }
        }
    }
    Ok(public)
}
