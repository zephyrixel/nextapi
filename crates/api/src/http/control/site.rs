use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::http::{
    error::{Error, ErrorEnvelope},
    response::tagged,
};

#[derive(Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Document {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub has_image: bool,
    pub title: String,
    pub body: String,
    pub published: bool,
}

#[derive(Serialize, ToSchema, Default)]
pub struct PublicContent {
    pub admin_only: bool,
    pub contact: Option<String>,
    pub icon: Option<String>,
    pub documents: Vec<Document>,
    pub login_terms: Option<String>,
    pub login_revision: Option<String>,
    pub prices: Vec<PublicPrice>,
    pub batch_limit: u8,
    pub prompt_bytes: u32,
}
#[derive(Serialize, ToSchema)]
pub struct PublicPrice {
    pub model: String,
    pub platform: String,
    pub dimension: String,
    pub price: String,
    pub denominator: String,
    pub output: Option<String>,
    pub cached: Option<String>,
}

type Published = Option<Arc<application::site::Publication>>;
type Metadata = crate::http::Operation<(), application::site::PublicSite>;
type Prices = crate::http::Operation<Vec<core_types::GroupId>, Vec<application::site::PublicPrice>>;

pub fn routes(
    publication: Published,
    prices: Prices,
    site: Metadata,
    registration_open: bool,
) -> Router {
    Router::new()
        .route(
            "/public/site",
            get(public_site).with_state((site, registration_open)),
        )
        .route(
            "/public/content",
            get(public_content).with_state((publication.clone(), prices)),
        )
        .route(
            "/public/documents/{id}/image",
            get(document_image).with_state(publication),
        )
}

#[utoipa::path(get,path="/api/v2/public/content",operation_id="publicContent",
    responses((status=200,body=PublicContent),(status="default",body=ErrorEnvelope)))]
pub async fn public_content(
    State((publication, read)): State<(Published, Prices)>,
) -> Result<Json<PublicContent>, Error> {
    let groups = publication
        .as_deref()
        .map(|site| site.public_groups.clone())
        .unwrap_or_default();
    Ok(Json(content(publication.as_deref(), read(groups).await?)))
}

async fn document_image(
    State(site): State<Published>,
    Path(id): Path<String>,
) -> Result<Response, Error> {
    let bytes = site
        .as_ref()
        .and_then(|p| p.documents.iter().find(|doc| doc.id == id))
        .and_then(|doc| doc.png.as_ref())
        .ok_or(Error::NotFound)?;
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

fn content(
    publication: Option<&application::site::Publication>,
    prices: Vec<application::site::PublicPrice>,
) -> PublicContent {
    let limits = PublicContent {
        batch_limit: gateway::media::MediaJobs::MAX_IMAGES,
        prompt_bytes: gateway::media::images::MAX_PROMPT_BYTES as u32,
        ..Default::default()
    };
    let Some(publication) = publication else {
        return limits;
    };
    PublicContent {
        admin_only: publication.admin_only,
        contact: publication.contact.clone(),
        icon: publication.icon.clone(),
        documents: publication
            .documents
            .iter()
            .map(|document| Document {
                id: document.id.clone(),
                has_image: document.png.is_some(),
                title: document.title.clone(),
                body: document.body.clone(),
                published: document.published,
            })
            .collect(),
        login_terms: publication.login_terms.clone(),
        login_revision: publication.revision(),
        prices: prices
            .into_iter()
            .map(|row| PublicPrice {
                model: row.model,
                platform: row.platform,
                dimension: row.dimension,
                price: row.price,
                denominator: row.denominator,
                output: row.output,
                cached: row.cached,
            })
            .collect(),
        ..limits
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Site {
    pub title: String,
    pub registration_open: bool,
    pub supported_locales: Vec<String>,
    pub revision: String,
}

#[utoipa::path(
    get, path = "/api/v2/public/site", operation_id = "publicSite", tag = "identity",
    responses(
        (status = 200, body = Site, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn public_site(
    State((site, registration_open)): State<(Metadata, bool)>,
) -> Result<Response, Error> {
    let row = site(()).await?;
    let revision = row.revision.to_string();
    Ok(tagged(
        &revision,
        Site {
            title: row.title,
            registration_open,
            supported_locales: vec!["zh".into(), "en".into()],
            revision: revision.clone(),
        },
    ))
}
