use application::write::Failure;
use axum::{
    Router,
    body::Bytes,
    extract::{Path, RawQuery, State},
    http::{HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use commerce::{BoundedNotice, NoticeMethod, RailReply};
use serde::{Deserialize, Serialize};
use std::future::Future;
use utoipa::ToSchema;

use super::error::Error;

#[derive(Deserialize)]
struct Callback {
    method: String,
    revision: Option<u64>,
}

pub fn notices<S, F, Fut>(confirm: F) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    F: Fn(String, Option<u64>, BoundedNotice) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<RailReply, Failure>> + Send + 'static,
{
    Router::new()
        .route(
            "/payments/{method}/notify",
            get(notice::<F, Fut>).post(notice::<F, Fut>),
        )
        .route(
            "/payments/{method}/{revision}/notify",
            get(notice::<F, Fut>).post(notice::<F, Fut>),
        )
        .with_state(confirm)
}

async fn notice<F, Fut>(
    State(confirm): State<F>,
    Path(callback): Path<Callback>,
    http: Method,
    RawQuery(raw): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Error>
where
    F: Fn(String, Option<u64>, BoundedNotice) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<RailReply, Failure>> + Send + 'static,
{
    let method = match http {
        Method::GET => NoticeMethod::Get,
        Method::POST => NoticeMethod::Post,
        _ => return Err(Error::InvalidInput),
    };
    let notice = BoundedNotice {
        method,
        raw_query: raw.unwrap_or_default().into_bytes().into_boxed_slice(),
        headers: headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.as_bytes().into()))
            .collect(),
        body: body.as_ref().into(),
    };
    let reply = confirm(callback.method, callback.revision, notice).await?;
    Ok((
        StatusCode::from_u16(reply.status).map_err(|_| Error::Unavailable)?,
        [("content-type", reply.content_type)],
        reply.body.into_vec(),
    )
        .into_response())
}

pub mod wechat;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaymentMethod {
    #[cfg(feature = "fixtures")]
    Simulated,
    Easypay,
    Alipay,
    WxpayNative,
    WxpayJsapi,
    Stripe,
    Airwallex,
}
