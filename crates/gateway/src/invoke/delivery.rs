use super::Rejection;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureCode {
    InvalidInput,
    Unauthenticated,
    Forbidden,
    NotFound,
    Conflict,
    RevisionMismatch,
    Unsatisfied,
    RateLimited,
    Capacity,
    Upstream,
    Unavailable,
    Timeout,
}

#[derive(Debug)]
pub struct DeliveryError {
    pub code: FailureCode,
    pub retry_after: Option<u32>,
}

impl DeliveryError {
    pub fn from_code(code: FailureCode) -> Self {
        Self {
            code,
            retry_after: None,
        }
    }

    pub fn apply_rule(&mut self, status: i32, retry: Option<i32>) {
        if let Some(code) = configured_status(status) {
            self.code = code;
            self.retry_after = retry.and_then(|seconds| retry_seconds(status, seconds));
        }
    }
}

pub(super) fn configured_status(status: i32) -> Option<FailureCode> {
    Some(match status {
        422 => FailureCode::Unsatisfied,
        429 => FailureCode::RateLimited,
        502 => FailureCode::Upstream,
        503 => FailureCode::Unavailable,
        504 => FailureCode::Timeout,
        _ => return None,
    })
}

impl From<Rejection> for DeliveryError {
    fn from(reason: Rejection) -> Self {
        Self::from_code(match reason {
            Rejection::InvalidInput => FailureCode::InvalidInput,
            Rejection::Forbidden => FailureCode::Forbidden,
            Rejection::Unsatisfied => FailureCode::Unsatisfied,
            Rejection::Capacity => FailureCode::Capacity,
            Rejection::Upstream => FailureCode::Upstream,
        })
    }
}

impl From<pool::WaitError> for DeliveryError {
    fn from(error: pool::WaitError) -> Self {
        Self::from_code(match error {
            pool::WaitError::Full => FailureCode::RateLimited,
            pool::WaitError::Expired => FailureCode::Capacity,
            pool::WaitError::Unavailable => FailureCode::Unavailable,
        })
    }
}

pub(super) fn retry_seconds(status: i32, seconds: i32) -> Option<u32> {
    (matches!(status, 429 | 503) && (1..=3600).contains(&seconds)).then_some(seconds as u32)
}

impl super::Failure<DeliveryError> {
    pub fn for_delivery(self) -> (&'static str, DeliveryError) {
        use super::Failure;
        match self {
            Failure::Selection(error) if error.code == FailureCode::Unsatisfied => {
                ("no_candidate", error)
            }
            Failure::Selection(error) | Failure::Admission(error) => ("admission", error),
            Failure::Content(error) => ("content", error),
            Failure::Relay(cause, error) => (super::relay_error_cause(cause), error),
        }
    }
}
