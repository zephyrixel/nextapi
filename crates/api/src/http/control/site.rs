use application::site::PublicSiteStore;
use std::{future::Future, sync::Arc};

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

pub fn routes<C, F, E, I>(content: C, image: I) -> Router
where
    C: Fn() -> F + Clone + Send + Sync + 'static,
    F: Future<Output = Result<PublicContent, E>> + Send + 'static,
    E: IntoResponse + 'static,
    I: Fn(&str) -> Option<Arc<[u8]>> + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/public/content",
            get(public_content::<C, F, E>).with_state(content),
        )
        .route(
            "/public/documents/{id}/image",
            get(document_image::<I>).with_state(image),
        )
}

#[utoipa::path(get,path="/api/v2/public/content",operation_id="publicContent",
    responses((status=200,body=PublicContent),(status="default",body=ErrorEnvelope)))]
pub async fn public_content<C, F, E>(State(read): State<C>) -> Result<Json<PublicContent>, E>
where
    C: Fn() -> F,
    F: Future<Output = Result<PublicContent, E>>,
{
    read().await.map(Json)
}

async fn document_image<I: Fn(&str) -> Option<Arc<[u8]>>>(
    State(image): State<I>,
    Path(id): Path<String>,
) -> Result<Response, Error> {
    let bytes = image(&id).ok_or(Error::NotFound)?;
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

pub fn content(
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
    let visible = access::site::visible(publication.admin_only, false);
    PublicContent {
        admin_only: publication.admin_only,
        contact: publication.contact.clone().filter(|_| visible),
        icon: publication.icon.clone().filter(|_| visible),
        documents: publication
            .published()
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
pub async fn public_site<S: PublicSiteStore>(
    State((site, registration_open)): State<(S, bool)>,
) -> Result<Response, Error> {
    let row = site.public_site().await?;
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

pub fn metadata<S: PublicSiteStore>(store: S, registration_open: bool) -> Router {
    Router::new().route(
        "/public/site",
        get(public_site::<S>).with_state((store, registration_open)),
    )
}
