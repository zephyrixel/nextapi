use axum::{
    extract::Request,
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
};
static ASSETS: &[(&str, &str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/assets.rs"));

pub async fn serve(req: Request) -> Response {
    let path = req.uri().path();
    let navigation = req
        .headers()
        .get("accept")
        .and_then(|s| s.to_str().ok())
        .is_some_and(|v| v.contains("text/html"));
    let route = if navigation
        && !path.contains('.')
        && ![
            "api",
            "v1",
            "v1beta",
            "ws",
            "backend-api",
            "assets",
            "payments",
        ]
        .contains(&path.split('/').nth(1).unwrap_or_default())
    {
        "/index.html"
    } else {
        path
    };
    if req.method() == Method::GET
        && let Some((_, mime, bytes)) = ASSETS.iter().find(|a| a.0 == route)
    {
        return ([("content-type", *mime)], *bytes).into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}
