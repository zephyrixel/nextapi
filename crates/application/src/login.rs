use crate::write::Failure;
use access::{Actor, session::SessionRequest};
use std::future::Future;

/// An unpublished site accepts no asserted revision. A deployment without
/// a site (simulation) skips the comparison entirely.
#[derive(Clone, Default)]
pub enum Terms {
    #[default]
    Unconfigured,
    Published(Option<String>),
}

impl Terms {
    pub fn check(&self, presented: Option<&str>) -> Result<(), Failure> {
        match self {
            Self::Unconfigured => Ok(()),
            Self::Published(expected) => crate::site::check_terms(expected.as_deref(), presented),
        }
    }
}

pub struct Password {
    pub name: String,
    pub password: String,
    pub terms_revision: Option<String>,
}

impl Password {
    pub fn validate(&self, terms: &Terms) -> Result<(), Failure> {
        terms.check(self.terms_revision.as_deref())?;
        if !access::session::valid_login(&self.name, &self.password) {
            return Err(Failure::Authentication);
        }
        Ok(())
    }
}

pub enum Outcome {
    Factor { flow_id: String },
    ConfirmEmail { flow_id: String },
    Authenticated { actor: Box<Actor>, value: String },
}

pub trait Sessions: Clone + Send + Sync + 'static {
    fn password(
        &self,
        attempt: Password,
        locale: &'static str,
    ) -> impl Future<Output = Result<Outcome, Failure>> + Send;
    fn issue(
        &self,
        request: SessionRequest,
    ) -> impl Future<Output = Result<(Actor, String), Failure>> + Send;
    fn logout(&self, digest: Vec<u8>) -> impl Future<Output = Result<(), Failure>> + Send;
}
