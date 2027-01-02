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
use utoipa::ToSchema;

use super::{Operation, error::Error};

type Notification = (String, Option<u64>, BoundedNotice);
type Confirm = Operation<Notification, RailReply>;

#[derive(Deserialize)]
struct Callback {
    method: String,
    revision: Option<u64>,
}

pub fn notices(confirm: Confirm) -> Router {
    Router::new()
        .route("/payments/{method}/notify", get(notice).post(notice))
        .route(
            "/payments/{method}/{revision}/notify",
            get(notice).post(notice),
        )
        .with_state(confirm)
}

async fn notice(
    State(confirm): State<Confirm>,
    Path(callback): Path<Callback>,
    http: Method,
    RawQuery(raw): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Error> {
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
    let reply = confirm((callback.method, callback.revision, notice)).await?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn both_notification_paths_preserve_original_input() {
        const QUERY: &str = "synthetic=a+b&synthetic=a%20b";
        const BODY: &[u8] = b"synthetic\x00\xff";
        let confirm: Confirm = crate::http::bind(
            (),
            |(), (method, revision, notice): Notification| async move {
                assert_eq!(method, "synthetic");
                match notice.method {
                    NoticeMethod::Get => assert!(revision.is_none()),
                    NoticeMethod::Post => assert_eq!(revision, Some(7)),
                }
                assert_eq!(notice.raw_query.as_ref(), QUERY.as_bytes());
                assert_eq!(notice.body.as_ref(), BODY);
                assert!(notice.headers.iter().any(|(name, value)| {
                    name == "x-synthetic" && value.as_ref() == b"synthetic-input"
                }));
                Ok::<_, application::write::Failure>(RailReply {
                    status: 202,
                    content_type: "text/plain".into(),
                    body: b"synthetic-output".as_slice().into(),
                })
            },
        );
        let routes = notices(confirm);
        for (method, path) in [
            ("GET", "/payments/synthetic/notify"),
            ("POST", "/payments/synthetic/7/notify"),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(format!("{path}?{QUERY}"))
                .header("x-synthetic", "synthetic-input")
                .body(Body::from(BODY))
                .unwrap();
            let response = routes.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::ACCEPTED);
            assert_eq!(response.headers()["content-type"], "text/plain");
            let bytes = axum::body::to_bytes(response.into_body(), 64)
                .await
                .unwrap();
            assert_eq!(bytes.as_ref(), b"synthetic-output");
        }
    }
}
