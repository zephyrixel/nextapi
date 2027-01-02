pub mod audio;
pub mod images;
pub mod realtime;
pub mod video;
pub const SEEDANCE: &str = "/contents/generations/tasks";
pub(super) fn is_path(path: &str) -> bool {
    [
        "/videos",
        "/files",
        "/tts",
        "/stt",
        "/custom-voices",
        "/realtime",
        SEEDANCE,
        "/v3/contents/generations/tasks",
        "/api/v3/contents/generations/tasks",
    ]
    .iter()
    .any(|base| {
        path.strip_prefix(base)
            .is_some_and(|s| s.is_empty() || s.starts_with('/'))
    })
}

pub fn download(mime: String, data: Vec<u8>) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    (
        [
            ("content-type", mime.as_str()),
            ("cache-control", "private, no-store"),
            ("x-content-type-options", "nosniff"),
        ],
        data,
    )
        .into_response()
}

pub mod voices;
type Slots = std::sync::Arc<tokio::sync::Semaphore>;
