use application::write::Failure;
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

tokio::task_local! { pub(super) static REQUEST_ID: String; }

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[schema(as = ErrorCode)]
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
    Capacity,
    Upstream,
    Unavailable,
    Timeout,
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
            Self::RateLimited | Self::Capacity => StatusCode::TOO_MANY_REQUESTS,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            Self::Timeout => StatusCode::GATEWAY_TIMEOUT,
            Self::Upstream => StatusCode::BAD_GATEWAY,
        };
        let retry_after = matches!(self, Self::RateLimited).then_some(60);
        response(self, status, retry_after)
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct FieldError {
    pub field: String,
    pub row_id: Option<String>,
    pub code: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ApiError {
    pub code: Error,
    pub message: String,
    pub request_id: String,
    pub field_errors: Option<Vec<FieldError>>,
    pub retry_after_ms: Option<u32>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ErrorEnvelope {
    pub error: ApiError,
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
