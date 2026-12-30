use axum::{
    extract::Request,
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
};
static ASSETS: &[(&str, &str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/assets.rs"));

fn asset(path: &str) -> Option<Response> {
    let (_, mime, bytes) = ASSETS.iter().find(|a| a.0 == path)?;
    Some(([("content-type", *mime)], *bytes).into_response())
}

// An API client's */* must not opt into the console.
pub(super) fn navigation(req: &Request) -> Option<Response> {
    let path = req.uri().path();
    if req.method() != Method::GET
        || path.contains('.')
        || matches!(
            path.split('/').nth(1)?,
            "api" | "v1" | "v1beta" | "ws" | "backend-api" | "assets" | "payments"
        )
    {
        return None;
    }
    let html = req
        .headers()
        .get_all("accept")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|item| {
            let mut parts = item.split(';').map(str::trim);
            parts
                .next()
                .is_some_and(|mime| mime.eq_ignore_ascii_case("text/html"))
                && !parts
                    .any(|p| p.strip_prefix("q=").and_then(|v| v.parse::<f32>().ok()) == Some(0.0))
        });
    if html { asset("/index.html") } else { None }
}

pub async fn serve(req: Request) -> Response {
    if req.method() == Method::GET
        && let Some(response) = navigation(&req).or_else(|| asset(req.uri().path()))
    {
        return response;
    }
    StatusCode::NOT_FOUND.into_response()
}
