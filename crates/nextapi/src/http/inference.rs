use axum::{extract::Request, response::Response};

pub enum Prefix {
    V1,
    Gemini,
    RootAlias,
    Codex,
    Antigravity,
    Seedance,
}

pub enum Endpoint {
    Inference {
        prefix: Prefix,
        head: wire::RequestHead,
    },
    SelfCheck,
}

pub struct Context {
    pub endpoint: Endpoint,
    pub request_id: String,
    pub subject: access::Principal,
    pub deadline: std::time::Instant,
    pub cancellation: crate::adapters::Cancellation,
}

pub async fn infer(_request: Request, _context: Context) -> Response {
    todo!()
}
