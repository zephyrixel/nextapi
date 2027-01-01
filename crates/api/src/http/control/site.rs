use std::{future::Future, sync::Arc};

use axum::{
    Json, Router,
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use utoipa::ToSchema;

use crate::http::error::{Error, ErrorEnvelope};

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
