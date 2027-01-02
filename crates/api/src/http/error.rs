use application::write::Failure;
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use gateway::invoke::delivery::{DeliveryError, FailureCode};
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

impl From<access::Denial> for Error {
    fn from(_: access::Denial) -> Self {
        Self::Forbidden
    }
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        // Only the response boundary may collapse an unknown commit into unavailability.
        Self::from(FailureCode::from(failure))
    }
}

impl Error {
    fn status(&self) -> StatusCode {
        match self {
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
        }
    }
}

impl From<FailureCode> for Error {
    fn from(code: FailureCode) -> Self {
        match code {
            FailureCode::InvalidInput => Self::InvalidInput,
            FailureCode::Unauthenticated => Self::Unauthenticated,
            FailureCode::Forbidden => Self::Forbidden,
            FailureCode::NotFound => Self::NotFound,
            FailureCode::Conflict => Self::Conflict,
            FailureCode::RevisionMismatch => Self::RevisionMismatch,
            FailureCode::Unsatisfied => Self::Unsatisfied,
            FailureCode::RateLimited => Self::RateLimited,
            FailureCode::Capacity => Self::Capacity,
            FailureCode::Upstream => Self::Upstream,
            FailureCode::Unavailable => Self::Unavailable,
            FailureCode::Timeout => Self::Timeout,
        }
    }
}

pub fn delivery_response(failure: DeliveryError) -> Response {
    response(failure.code.into(), failure.retry_after)
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let retry_after = matches!(self, Self::RateLimited).then_some(60);
        response(self, retry_after)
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

fn response(code: Error, retry_after: Option<u32>) -> Response {
    let status = code.status();
    let request_id = REQUEST_ID.try_with(Clone::clone).unwrap_or_default();
    let mut response = (
        status,
        [("x-request-id", request_id.clone())],
        Json(ErrorEnvelope {
            error: ApiError {
                code,
                message: status
                    .canonical_reason()
                    .unwrap_or("Request failed")
                    .to_owned(),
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

impl From<core_types::IdError> for Error {
    fn from(_: core_types::IdError) -> Self {
        Self::InvalidInput
    }
}
