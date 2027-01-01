use crate::http::common::*;
use application::factors::Sensitive;
pub(crate) use runtime::identity::factors::{Confirmation, Verification};

pub(super) async fn verify(
    verification: &Verification,
    issuer: &super::identity::Issuer,
    flow: String,
    code: String,
) -> Result<Response> {
    let (user, revision, generation) = verification.verify(digest(flow), &code).await?;
    super::identity::issue(issuer, user, revision, None, Some(generation)).await
}

pub(crate) async fn sensitive(verification: &Verification, user: i64, h: &HeaderMap) -> Result<()> {
    Ok(verification
        .sensitive(user, api::http::session::authenticator_code(h))
        .await?)
}

pub(crate) async fn reauthenticate(
    confirmation: &Confirmation,
    actor: &access::Actor,
    password: String,
) -> Result<()> {
    confirm(confirmation, actor.id, actor.name.clone(), password)
        .await
        .map_err(Into::into)
}

pub(crate) async fn confirm(
    confirmation: &Confirmation,
    user: i64,
    name: String,
    password: String,
) -> std::result::Result<(), api::http::error::Error> {
    use runtime::identity::factors::ConfirmationError;
    confirmation
        .verify(user, &name, password)
        .await
        .map_err(|error| match error {
            ConfirmationError::Rejected(failure) => failure.into(),
            ConfirmationError::Capacity => api::http::error::Error::Capacity,
        })
}
