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
pub async fn content(State(app): State<Services>) -> Result<Json<PublicContent>> {
    let limits = PublicContent {
        batch_limit: crate::http::images::MAX_IMAGES,
        prompt_bytes: crate::http::images::MAX_PROMPT_BYTES as u32,
        ..Default::default()
    };
    let Some(config) = app.integrations() else {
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
            for row in app.store.public_prices(&p.public_groups).await? {
                let ops: &[&str] = match row.dimension.as_str() {
                    "images" => &["images"],
                    "total_tokens" => &[
                        "chat",
                        "responses",
                        "messages",
                        "generateContent",
                        "embeddings",
                        "interactions",
                        "systemone",
                    ],
                    "search_success" => &["web_search", "alpha_search", "x_search", "proxy_search"],
                    "cache_storage" => &["cachedContents"],
                    "speech" => &["tts"],
                    "video" => &["video"],
                    "audio" => &["stt"],
                    "realtime_audio" => &["realtime"],
                    _ => continue,
                };
                if !ops.iter().any(|op| {
                    app.deployment
                        .route(row.group_id, &row.platform, &row.model, op)
                        .is_some()
                }) {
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
    State(app): State<Services>,
    Path(id): Path<String>,
) -> Result<Response> {
    let bytes = app
        .integrations()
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
