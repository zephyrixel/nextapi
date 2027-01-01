use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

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
#[derive(Clone, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Document {
    #[serde(default)]
    id: String,
    #[serde(default, skip_serializing, deserialize_with = "image")]
    #[schema(ignore)]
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
            .filter(|d| !self.admin_only && d.published)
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
#[derive(Serialize, ToSchema, Default)]
pub struct PublicContent {
    admin_only: bool,
    contact: Option<String>,
    icon: Option<String>,
    documents: Vec<Document>,
    login_terms: Option<String>,
    login_revision: Option<String>,
    prices: Vec<PublicPrice>,
    batch_limit: u8,
    prompt_bytes: u32,
}
#[derive(Serialize, ToSchema)]
pub struct PublicPrice {
    model: String,
    platform: String,
    dimension: String,
    price: String,
    denominator: String,
    output: Option<String>,
    cached: Option<String>,
}

#[utoipa::path(get,path="/api/v2/public/content",operation_id="publicContent",
    responses((status=200,body=PublicContent),(status="default",body=ErrorEnvelope)))]
pub async fn content(
    State(integrations): State<crate::integrations::Configured>,
    State(members): State<storage::PgMembers>,
    State(model_routes): State<crate::routing::ModelRoutes>,
) -> Result<Json<PublicContent>> {
    let limits = PublicContent {
        batch_limit: crate::http::images::MAX_IMAGES,
        prompt_bytes: crate::http::images::MAX_PROMPT_BYTES as u32,
        ..Default::default()
    };
    let Some(config) = integrations.as_ref() else {
        return Ok(Json(limits));
    };
    let p = &config.publication;
    let mut public = PublicContent {
        admin_only: p.admin_only,
        login_terms: p.login_terms.clone(),
        login_revision: p.revision(),
        ..limits
    };
    if !p.admin_only {
        public.contact = p.contact.clone();
        public.icon = p.icon.clone();
        public.documents = p.published().cloned().collect();
        if !p.public_groups.is_empty() {
            let groups = p
                .public_groups
                .iter()
                .copied()
                .map(core_types::GroupId::try_from)
                .collect::<std::result::Result<Vec<_>, _>>()?;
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
    Ok(Json(public))
}

pub async fn document_image(
    State(integrations): State<crate::integrations::Configured>,
    Path(id): Path<String>,
) -> Result<Response> {
    let bytes = integrations
        .as_ref()
        .and_then(|c| c.publication.published().find(|d| d.id == id))
        .and_then(|doc| doc.png.as_ref())
        .ok_or(ErrorCode::NotFound)?;
    Ok((
        [
            ("content-type", "image/png"),
            ("cache-control", "no-store"),
            ("x-content-type-options", "nosniff"),
        ],
        bytes.to_vec(),
    )
        .into_response())
}
