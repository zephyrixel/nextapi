use crate::write::Failure;

pub struct ExternalPolicy {
    pub admin_only: bool,
    pub terms_revision: Option<String>,
    pub external_group: Option<i64>,
    pub first_binding_group: Option<i64>,
    pub email_registration_restricted: bool,
}

pub enum Purpose {
    Login { terms_revision: Option<String> },
    Register { terms_revision: Option<String> },
    Bind,
    Account { account_id: String },
}

#[derive(Copy, Clone)]
pub enum Region {
    Cn,
    Sgp,
}

#[derive(Clone)]
pub enum ChallengeProvider {
    Tencent {
        app_id: String,
    },
    Aliyun {
        region: Region,
        prefix: String,
        scene_id: String,
    },
}

pub fn email_restricts_external(
    registration_open: bool,
    requires_invitation: bool,
    requires_challenge: bool,
    has_terms: bool,
) -> bool {
    !registration_open || requires_invitation || requires_challenge || has_terms
}

pub enum BrowserProvider {
    Identity,
    Upstream,
}

impl BrowserProvider {
    pub fn select(direct: bool, upstream: bool) -> Result<Self, Failure> {
        match (direct, upstream) {
            (true, _) => Err(Failure::Denied),
            (false, true) => Ok(Self::Upstream),
            (false, false) => Ok(Self::Identity),
        }
    }

    pub fn visible(&self, admin_only: bool) -> bool {
        matches!(self, Self::Upstream) || access::site::visible(admin_only, false)
    }
}

pub fn provider_registration(enabled: bool, social: bool, email_restricted: bool) -> bool {
    enabled && !(social && email_restricted)
}

pub struct FlowStart {
    pub url: String,
    pub browser: String,
    pub callback: String,
}

pub struct ReturnedFlow {
    pub name: String,
    pub state: String,
    pub browser: Result<String, Failure>,
    pub code: Option<String>,
    pub denied: bool,
}

pub enum FlowEnd {
    AccountAuthorized,
    Bound {
        return_path: Option<String>,
    },
    Login {
        outcome: crate::login::Outcome,
        return_path: Option<String>,
    },
}

pub mod email;

pub type Issuers = std::sync::Arc<[(String, String)]>;

pub fn linked_providers(issuers: &[(String, String)], linked: &[String]) -> Vec<String> {
    issuers
        .iter()
        .filter(|(_, issuer)| linked.contains(issuer))
        .map(|(name, _)| name.clone())
        .collect()
}

pub fn issuer<'a>(issuers: &'a [(String, String)], provider: &str) -> Result<&'a str, Failure> {
    issuers
        .iter()
        .find(|(name, _)| name == provider)
        .map(|(_, issuer)| issuer.as_str())
        .ok_or(Failure::Missing)
}
pub trait AccountSecurity: Clone + Send + Sync + 'static {
    fn verify(
        &self,
        flow: String,
        code: String,
    ) -> impl Future<Output = Result<(access::Actor, String), Failure>> + Send;
    fn change_password(
        &self,
        actor: &access::Actor,
        factor: Option<&str>,
        current: String,
        new: String,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn end_all(&self, actor: &access::Actor) -> impl Future<Output = Result<(), Failure>> + Send;
    fn unlink(
        &self,
        actor: &access::Actor,
        factor: Option<&str>,
        cmd: crate::write::AuthenticatedWrite,
        issuer: &str,
        issuers: &[(String, String)],
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
pub enum Binding {
    Request {
        password: String,
        session: Vec<u8>,
        factor: Option<String>,
        locale: &'static str,
    },
    Confirm {
        code: String,
    },
}

pub struct ExternalBegin {
    pub name: String,
    pub purpose: Purpose,
    pub return_path: Result<Option<String>, Failure>,
    pub session: Result<Vec<u8>, Failure>,
}
pub struct ExternalReturn {
    pub path: String,
    pub flow: ReturnedFlow,
    pub session: Result<Option<Vec<u8>>, Failure>,
}

pub enum StartAction {
    Anonymous { register: bool },
    Bind,
    Account(i64),
}
pub enum Association {
    Bind {
        session: Vec<u8>,
        group: Option<i64>,
    },
    Login(ExternalLogin),
}
#[derive(Clone, Copy)]
pub enum ExternalLogin {
    Existing,
    MayRegister { group: Option<i64> },
}
impl ExternalLogin {
    pub fn provision(self) -> Result<Option<i64>, Failure> {
        match self {
            Self::Existing => Err(Failure::Authentication),
            Self::MayRegister { group } => Ok(group),
        }
    }
}

impl ExternalPolicy {
    /// Hidden providers must not be advertised even when registration is disabled.
    pub fn login_option(
        &self,
        direct: bool,
        upstream: bool,
        enabled: bool,
        social: bool,
    ) -> Option<bool> {
        BrowserProvider::select(direct, upstream)
            .ok()?
            .visible(self.admin_only)
            .then(|| provider_registration(enabled, social, self.email_registration_restricted))
    }

    pub fn purpose(
        &self,
        purpose: Purpose,
        provider: BrowserProvider,
        has_return: bool,
        provider_registration: bool,
    ) -> Result<StartAction, Failure> {
        let register = matches!(purpose, Purpose::Register { .. });
        match (purpose, provider) {
            (
                Purpose::Login { terms_revision } | Purpose::Register { terms_revision },
                BrowserProvider::Identity,
            ) => {
                if !access::site::visible(self.admin_only, false) {
                    return Err(Failure::Forbidden);
                }
                crate::site::check_terms(
                    self.terms_revision.as_deref(),
                    terms_revision.as_deref(),
                )?;
                if register && !provider_registration {
                    return Err(Failure::Forbidden);
                }
                Ok(StartAction::Anonymous { register })
            }
            (Purpose::Bind, BrowserProvider::Identity) => Ok(StartAction::Bind),
            (Purpose::Account { account_id }, BrowserProvider::Upstream) if !has_return => {
                account_id
                    .parse()
                    .ok()
                    .filter(|id| *id > 0)
                    .map(StartAction::Account)
                    .ok_or(Failure::Invalid)
            }
            _ => Err(Failure::Invalid),
        }
    }
    pub fn association(
        &self,
        session: Option<Vec<u8>>,
        register: bool,
        enabled: bool,
        social: bool,
    ) -> Result<Association, Failure> {
        if let Some(session) = session {
            return Ok(Association::Bind {
                session,
                group: self.first_binding_group,
            });
        }
        if register && !provider_registration(enabled, social, self.email_registration_restricted) {
            return Err(Failure::Forbidden);
        }
        Ok(Association::Login(if register {
            ExternalLogin::MayRegister {
                group: self.external_group,
            }
        } else {
            ExternalLogin::Existing
        }))
    }
}

/// One browser-bound authorization, consumed before exchanging the code.
pub struct PendingFlow {
    pub provider: String,
    pub verifier: Vec<u8>,
    pub session_digest: Option<Vec<u8>>,
    pub account_id: Option<i64>,
    pub register: bool,
    pub return_path: Option<String>,
}

impl PendingFlow {
    /// Anonymous login ignores any existing session. Binding and authorization
    /// always reload the original session, even when the browser omits it.
    pub fn bound_session(
        &self,
        current: Result<Option<Vec<u8>>, Failure>,
    ) -> Result<Option<&[u8]>, Failure> {
        let Some(bound) = self.session_digest.as_deref() else {
            return Ok(None);
        };
        if current?.as_deref().is_some_and(|value| value != bound) {
            return Err(Failure::Authentication);
        }
        Ok(Some(bound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_separates_user_login_and_upstream_authorization() {
        let identity = BrowserProvider::select(false, false).unwrap();
        assert!(identity.visible(false));
        assert!(!identity.visible(true));
        assert!(BrowserProvider::select(false, true).unwrap().visible(true));
        assert!(matches!(
            BrowserProvider::select(true, true),
            Err(Failure::Denied)
        ));
        assert!(!provider_registration(true, true, true));
        assert!(provider_registration(true, false, true));
    }

    fn policy() -> ExternalPolicy {
        ExternalPolicy {
            admin_only: false,
            terms_revision: Some("synthetic-terms".into()),
            external_group: Some(11),
            first_binding_group: Some(12),
            email_registration_restricted: true,
        }
    }

    #[test]
    fn provider_and_purpose_must_agree_before_starting_a_flow() {
        let policy = policy();
        let account = || Purpose::Account {
            account_id: "12".into(),
        };
        assert!(matches!(
            policy.purpose(account(), BrowserProvider::Upstream, false, false),
            Ok(StartAction::Account(12))
        ));
        assert!(matches!(
            policy.purpose(account(), BrowserProvider::Upstream, true, false),
            Err(Failure::Invalid)
        ));
        assert!(matches!(
            policy.purpose(account(), BrowserProvider::Identity, false, true),
            Err(Failure::Invalid)
        ));
        assert!(matches!(
            policy.purpose(
                Purpose::Login {
                    terms_revision: None
                },
                BrowserProvider::Identity,
                false,
                true
            ),
            Err(Failure::Invalid)
        ));
        assert!(matches!(
            policy.purpose(Purpose::Bind, BrowserProvider::Identity, true, false),
            Ok(StartAction::Bind)
        ));
    }

    #[test]
    fn bound_flow_rechecks_the_original_session_and_rejects_a_switch() {
        let mut flow = PendingFlow {
            provider: "synthetic-provider".into(),
            verifier: vec![],
            session_digest: None,
            account_id: None,
            register: false,
            return_path: None,
        };
        assert_eq!(flow.bound_session(Err(Failure::Authentication)), Ok(None));
        let original = b"synthetic-original".as_slice();
        flow.session_digest = Some(original.to_vec());
        assert_eq!(flow.bound_session(Ok(None)), Ok(Some(original)));
        assert_eq!(
            flow.bound_session(Ok(Some(original.to_vec()))),
            Ok(Some(original))
        );
        assert_eq!(
            flow.bound_session(Ok(Some(b"synthetic-other".to_vec()))),
            Err(Failure::Authentication)
        );
        assert_eq!(
            flow.bound_session(Err(Failure::Authentication)),
            Err(Failure::Authentication)
        );
    }

    #[test]
    fn association_separates_existing_login_signup_and_first_binding() {
        let policy = policy();
        assert!(matches!(
            policy.association(None, false, false, true),
            Ok(Association::Login(ExternalLogin::Existing))
        ));
        assert_eq!(
            ExternalLogin::Existing.provision(),
            Err(Failure::Authentication)
        );
        assert!(matches!(
            policy.association(None, true, true, true),
            Err(Failure::Forbidden)
        ));
        assert!(matches!(
            policy.association(None, true, true, false),
            Ok(Association::Login(ExternalLogin::MayRegister {
                group: Some(11)
            }))
        ));
        assert!(matches!(
            policy.association(Some(vec![1]), false, false, true),
            Ok(Association::Bind {
                group: Some(12),
                ..
            })
        ));
    }
}
