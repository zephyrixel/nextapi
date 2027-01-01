use application::write::Failure;
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

tokio::task_local! { pub(super) static REQUEST_ID: String; }

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    InvalidInput,
    Unauthenticated,
    Forbidden,
    NotFound,
    Conflict,
    RevisionMismatch,
    Unsatisfied,
    PreconditionRequired,
    RateLimited,
    Unavailable,
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Invalid => Self::InvalidInput,
            Failure::Authentication => Self::Unauthenticated,
            Failure::Forbidden => Self::Forbidden,
            Failure::Missing => Self::NotFound,
            Failure::Conflict => Self::Conflict,
            Failure::Stale => Self::RevisionMismatch,
            Failure::Denied => Self::Unsatisfied,
            Failure::Rate => Self::RateLimited,
            Failure::CommitUnknown | Failure::Unavailable => Self::Unavailable,
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match self {
            Self::InvalidInput => StatusCode::BAD_REQUEST,
            Self::Unauthenticated => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Conflict => StatusCode::CONFLICT,
            Self::RevisionMismatch => StatusCode::PRECONDITION_FAILED,
            Self::Unsatisfied => StatusCode::UNPROCESSABLE_ENTITY,
            Self::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            Self::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        };
        response(
            self,
            status,
            (status == StatusCode::TOO_MANY_REQUESTS).then_some(60),
        )
    }
}

pub fn response(code: impl Serialize, status: StatusCode, retry_after: Option<u32>) -> Response {
    #[derive(Serialize)]
    struct Envelope<C> {
        error: Body<C>,
    }
    #[derive(Serialize)]
    struct Body<C> {
        code: C,
        message: &'static str,
        request_id: String,
        field_errors: Option<()>,
        retry_after_ms: Option<u32>,
    }

    let request_id = REQUEST_ID.try_with(Clone::clone).unwrap_or_default();
    let mut response = (
        status,
        [("x-request-id", request_id.clone())],
        Json(Envelope {
            error: Body {
                code,
                message: status.canonical_reason().unwrap_or("Request failed"),
                request_id,
                field_errors: None,
                retry_after_ms: retry_after.map(|seconds| seconds.saturating_mul(1000)),
            },
        }),
    )
        .into_response();
    if let Some(seconds) = retry_after {
        response.headers_mut().insert("retry-after", seconds.into());
    }
    response
}
