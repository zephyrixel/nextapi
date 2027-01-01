use crate::write::Failure;

pub struct ExternalPolicy {
    pub admin_only: bool,
    pub terms_revision: Option<String>,
    pub external_group: Option<i64>,
    pub first_binding_group: Option<i64>,
    pub email_registration_restricted: bool,
}

impl ExternalPolicy {
    pub fn start(
        &self,
        terms: Option<&str>,
        registering: bool,
        provider_registration: bool,
    ) -> Result<(), Failure> {
        if self.admin_only {
            return Err(Failure::Forbidden);
        }
        if self.terms_revision.as_deref() != terms {
            return Err(Failure::Invalid);
        }
        if registering && !provider_registration {
            return Err(Failure::Forbidden);
        }
        Ok(())
    }

    pub fn finish(
        &self,
        registering: bool,
        provider_registration: bool,
        social: bool,
    ) -> Result<(), Failure> {
        if registering && (!provider_registration || social && self.email_registration_restricted) {
            return Err(Failure::Forbidden);
        }
        Ok(())
    }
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
pub enum Widget {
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

pub struct FlowEnd {
    pub login: Option<crate::login::Outcome>,
    pub redirect: String,
}
