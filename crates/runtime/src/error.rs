use crate::Error;
use providers::adaptation::AdaptationError;
pub(crate) fn oauth(error: providers::oauth::Error) -> Error {
    use providers::oauth::Error as OAuth;
    match error {
        OAuth::Invalid => Error::Invalid,
        OAuth::Revoked => Error::Authentication,
        OAuth::Denied => Error::Forbidden,
        OAuth::Limited => Error::Rate,
        OAuth::Unavailable => Error::Unavailable,
    }
}
pub(crate) fn adaptation(error: AdaptationError) -> Error {
    match error {
        AdaptationError::Invalid | AdaptationError::ToolCollision => Error::Invalid,
        AdaptationError::Capability => Error::Denied,
        AdaptationError::Binding => Error::Unavailable,
    }
}
