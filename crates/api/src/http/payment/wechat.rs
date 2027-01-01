use crate::http::{
    error::{Error, ErrorEnvelope},
    federation::{AuthorizationLink, Callback},
    session::{User, cookie, digest, session_digest},
};
use application::checkout::{self, BrowserCheckout};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};

#[utoipa::path(post,path="/api/v2/orders/{id}/wechat",operation_id="authorizePayment", tag = "super::payment",
    params(("id"=String,Path)),responses((status=200,body=AuthorizationLink),(status="default",body=ErrorEnvelope)))]
pub async fn wechat_start<C: BrowserCheckout>(
    State((checkout, origin)): State<(C, String)>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<Response, Error> {
    let authorization = checkout
        .start(actor.id, id, session_digest(&headers).ok())
        .await?;
    let secure = if origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    let browser = authorization.browser;
    let cookie = format!(
        "payment_flow={browser}; HttpOnly; SameSite=Lax; Path=/api/v2/wechat/payment/callback; Max-Age=300{secure}"
    );
    Ok((
        [("set-cookie", cookie)],
        Json(AuthorizationLink {
            url: authorization.url,
        }),
    )
        .into_response())
}

async fn callback<C: BrowserCheckout>(
    State(checkout): State<C>,
    headers: HeaderMap,
    Query(query): Query<Callback>,
) -> Result<Redirect, Error> {
    let browser = cookie(&headers, "payment_flow")?.ok_or(Error::Unauthenticated)?;
    let id = checkout
        .finish(checkout::Callback {
            state: digest(query.state),
            browser: digest(browser),
            session: cookie(&headers, "session")?.map(digest),
            code: query
                .code
                .filter(|s| !s.is_empty() && s.len() <= 512 && query.error.is_none()),
        })
        .await?;
    Ok(Redirect::to(&format!("/checkout/{id}")))
}

pub fn routes<C: BrowserCheckout>(checkout: C, origin: String) -> Router {
    Router::new()
        .route(
            "/orders/{id}/wechat",
            post(wechat_start::<C>).with_state((checkout.clone(), origin)),
        )
        .route(
            "/wechat/payment/callback",
            get(callback::<C>).with_state(checkout),
        )
}
