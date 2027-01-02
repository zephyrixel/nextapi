use crate::write::Failure;
use access::registration::{Challenge as Kind, Domains, Purpose, valid_code};

#[derive(Default)]
pub struct Policy {
    pub domains: Domains,
    pub registration_open: bool,
    pub require_invitation: bool,
    pub terms_revision: Option<String>,
    pub default_group: Option<i64>,
    pub confirm_login: bool,
    pub requires_challenge: bool,
}

impl Policy {
    pub fn valid(&self) -> bool {
        self.domains.valid() && self.default_group.is_none_or(|id| id > 0)
    }
    pub fn restricts_external(&self) -> bool {
        super::email_restricts_external(
            self.registration_open,
            self.require_invitation,
            self.requires_challenge,
            self.terms_revision.is_some(),
        )
    }
    pub fn allowed(&self, address: &str) -> bool {
        self.registration_open && self.domains.accepts(address)
    }
    pub fn mailbox(
        &self,
        admin_only: bool,
        raw: &str,
        purpose: Purpose,
    ) -> Result<String, Failure> {
        let address = self.domains.normalize(raw).ok_or(Failure::Invalid)?;
        if purpose == Purpose::Register
            && (!crate::site::registration_open(admin_only, self.registration_open)
                || !self.domains.accepts(&address))
        {
            return Err(Failure::Forbidden);
        }
        Ok(address)
    }
    /// Only registration can trigger a captcha, promotion or invitation lookup.
    pub fn request(&self, admin_only: bool, request: Request) -> Result<Delivery, Failure> {
        let address = self.mailbox(admin_only, &request.address, request.purpose)?;
        Ok(Delivery {
            address,
            kind: Kind::Registration(request.purpose),
            signup: (request.purpose == Purpose::Register).then_some(request.signup),
        })
    }

    pub fn login_confirmation(&self, verified: Option<String>) -> Option<String> {
        verified.filter(|_| self.confirm_login)
    }

    pub fn binding(&self, raw: &str) -> Result<String, Failure> {
        let address = self.domains.normalize(raw).ok_or(Failure::Invalid)?;
        if !self.domains.accepts(&address) {
            return Err(Failure::Forbidden);
        }
        Ok(address)
    }
    pub fn invitation(&self, code: Option<String>) -> Result<Option<String>, Failure> {
        match code {
            Some(value) if valid_code(&value) => Ok(Some(value)),
            None if !self.require_invitation => Ok(None),
            _ => Err(Failure::Invalid),
        }
    }
    pub fn invitation_preview(&self, code: String) -> Result<String, Failure> {
        if !self.registration_open {
            return Err(Failure::Forbidden);
        }
        self.invitation(Some(code))?.ok_or(Failure::Invalid)
    }

    pub fn signup(&self, input: Confirmation) -> Result<Option<Signup>, Failure> {
        match input.purpose {
            Purpose::Reset if input.promotion.is_some() => Err(Failure::Invalid),
            Purpose::Reset => Ok(None),
            Purpose::Register => {
                crate::site::check_terms(
                    self.terms_revision.as_deref(),
                    input.terms_revision.as_deref(),
                )?;
                let invitation = self.invitation(input.invitation)?;
                if input.promotion.as_deref().is_some_and(|s| !valid_code(s)) {
                    return Err(Failure::Invalid);
                }
                Ok(Some(Signup {
                    group: self.default_group,
                    terms: self.terms_revision.clone(),
                    promotion: input.promotion,
                    referral: input.referral,
                    invitation,
                }))
            }
        }
    }
    pub fn domain(&self, raw: &str) -> Result<Domain, Failure> {
        let domain = access::registration::normalize_domain(raw).ok_or(Failure::Invalid)?;
        Ok(Domain {
            allowed: self.allowed(&format!("@{domain}")),
            name: domain,
            limit: self.domains.limit,
        })
    }
}

pub struct Domain {
    pub name: String,
    pub allowed: bool,
    pub limit: Option<u32>,
}
pub struct Signup {
    pub group: Option<i64>,
    pub terms: Option<String>,
    pub promotion: Option<String>,
    pub referral: Option<String>,
    pub invitation: Option<String>,
}

pub struct SignupChecks {
    pub promotion: Option<String>,
    pub invitation: Option<String>,
    pub challenge: Option<String>,
}

pub struct Request {
    pub address: String,
    pub purpose: Purpose,
    pub signup: SignupChecks,
}

pub struct Delivery {
    pub address: String,
    pub kind: Kind,
    pub signup: Option<SignupChecks>,
}

pub fn promotion_domain<'a>(address: &'a str, code: &str) -> Result<&'a str, Failure> {
    if !valid_code(code) {
        return Err(Failure::Invalid);
    }
    address
        .split_once('@')
        .map(|(_, domain)| domain)
        .ok_or(Failure::Invalid)
}

pub struct Confirmation {
    pub referral: Option<String>,
    pub promotion: Option<String>,
    pub invitation: Option<String>,
    pub terms_revision: Option<String>,
    pub address: String,
    pub purpose: Purpose,
    pub code: String,
    pub password: String,
}
pub trait RegistrationService: Clone + Send + Sync + 'static {
    fn request(
        &self,
        input: Request,
        ip: std::net::IpAddr,
        locale: &str,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn confirm(&self, input: Confirmation) -> impl Future<Output = Result<(), Failure>> + Send;
    fn invitation(&self, code: String) -> impl Future<Output = Result<String, Failure>> + Send;
    fn promotion(
        &self,
        address: &str,
        code: String,
    ) -> impl Future<Output = Result<String, Failure>> + Send;
    fn domain(&self, raw: &str) -> impl Future<Output = Result<(Domain, i64), Failure>> + Send;
}

pub struct Registration<'a> {
    pub digest: &'a [u8],
    pub address: &'a str,
    pub verifier: &'a str,
    pub limit: Option<u32>,
    pub group: Option<i64>,
    pub promotion: Option<&'a [u8]>,
    pub referral: Option<&'a str>,
    pub invitation: Option<&'a [u8]>,
    pub terms: Option<&'a str>,
}

pub struct NewChallenge<'a> {
    pub kind: access::registration::Challenge,
    pub address: &'a str,
    pub digest: &'a [u8],
    pub sealed: &'a [u8],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_checks_do_not_block_recovery() {
        let mut policy = Policy {
            registration_open: true,
            require_invitation: true,
            ..Policy::default()
        };
        let domain = "example.invalid";
        policy.domains.allowed.insert(domain.into());
        policy.domains.plus.insert(domain.into());
        let request = |purpose| Request {
            address: "Synthetic+Test@EXAMPLE.INVALID".into(),
            purpose,
            signup: SignupChecks {
                promotion: None,
                invitation: None,
                challenge: None,
            },
        };
        let registration = policy.request(false, request(Purpose::Register)).unwrap();
        assert_eq!(registration.address, "synthetic@example.invalid");
        assert!(registration.signup.is_some());
        assert_eq!(policy.invitation(None), Err(Failure::Invalid));
        assert!(matches!(
            policy.request(true, request(Purpose::Register)),
            Err(Failure::Forbidden)
        ));
        policy.domains.blocked.insert(domain.into());
        assert!(matches!(
            policy.request(false, request(Purpose::Register)),
            Err(Failure::Forbidden)
        ));
        let reset = policy.request(true, request(Purpose::Reset)).unwrap();
        assert_eq!(reset.address, registration.address);
        assert!(reset.signup.is_none());
    }
}
