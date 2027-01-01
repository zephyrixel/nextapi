use application::write::Failure;
use providers::adaptation::AdaptationError;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("invalidinput")]
    InvalidInput,
    #[error("unauthenticated")]
    Unauthenticated,
    #[error("forbidden")]
    Forbidden,
    #[error("notfound")]
    NotFound,
    #[error("conflict")]
    Conflict,
    #[error("revisionmismatch")]
    RevisionMismatch,
    #[error("unsatisfied")]
    Unsatisfied,
    #[error("ratelimited")]
    RateLimited,
    #[error("capacity")]
    Capacity,
    #[error("upstream")]
    Upstream,
    #[error("unavailable")]
    Unavailable,
    #[error("timeout")]
    Timeout,
}

impl From<storage::StorageError> for Error {
    fn from(error: storage::StorageError) -> Self {
        Failure::from(error).into()
    }
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        match error {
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

impl From<core_types::IdError> for Error {
    fn from(_: core_types::IdError) -> Self {
        Self::InvalidInput
    }
}

impl From<providers::oauth::Error> for Error {
    fn from(error: providers::oauth::Error) -> Self {
        use providers::oauth::Error as OAuth;
        match error {
            OAuth::Invalid => Self::InvalidInput,
            OAuth::Revoked => Self::Unauthenticated,
            OAuth::Denied => Self::Forbidden,
            OAuth::Limited => Self::RateLimited,
            OAuth::Unavailable => Self::Unavailable,
        }
    }
}

impl From<AdaptationError> for Error {
    fn from(error: AdaptationError) -> Self {
        match error {
            AdaptationError::Invalid | AdaptationError::ToolCollision => Self::InvalidInput,
            AdaptationError::Capability => Self::Unsatisfied,
            AdaptationError::Binding => Self::Unavailable,
        }
    }
}

impl From<crate::sealing::Error> for Error {
    fn from(error: crate::sealing::Error) -> Self {
        match error {
            crate::sealing::Error::Invalid => Self::InvalidInput,
            crate::sealing::Error::Unavailable => Self::Unavailable,
        }
    }
}

impl From<Error> for gateway::invoke::delivery::FailureCode {
    fn from(error: Error) -> Self {
        match error {
        Error::InvalidInput => Self::InvalidInput,
        Error::Unauthenticated => Self::Unauthenticated,
        Error::Forbidden => Self::Forbidden,
        Error::NotFound => Self::NotFound,
        Error::Conflict => Self::Conflict,
        Error::RevisionMismatch => Self::RevisionMismatch,
        Error::Unsatisfied => Self::Unsatisfied,
        Error::RateLimited => Self::RateLimited,
        Error::Capacity => Self::Capacity,
        Error::Upstream => Self::Upstream,
        Error::Unavailable => Self::Unavailable,
        Error::Timeout => Self::Timeout,
    }
    }
}
