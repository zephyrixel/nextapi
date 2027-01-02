#[derive(Clone, Copy)]
pub struct ConsolePolicy {
    pub admin_only: bool,
    pub exempt_admin_control: bool,
}

impl ConsolePolicy {
    pub fn throttle(
        self,
        actor: &crate::Actor,
        heavy: bool,
    ) -> Result<Option<(&'static str, i64)>, crate::Denial> {
        if !crate::site::visible(self.admin_only, actor.admin) {
            return Err(crate::Denial::OutsideScope);
        }
        if actor.admin && self.exempt_admin_control {
            return Ok(None);
        }
        Ok(Some(if heavy { ("heavy", 60) } else { ("user", 1200) }))
    }

    pub fn admin(actor: &crate::Actor) -> Result<(), crate::Denial> {
        if actor.admin {
            Ok(())
        } else {
            Err(crate::Denial::OutsideScope)
        }
    }
}

const PASSWORD_LENGTH: std::ops::RangeInclusive<usize> = 12..=256;

pub fn valid_new_password(password: &str) -> bool {
    PASSWORD_LENGTH.contains(&password.len())
}

pub fn valid_presented_password(password: &str) -> bool {
    PASSWORD_LENGTH.contains(&password.len())
}

pub const LIFETIME_SECONDS: u32 = 8 * 60 * 60;

pub fn valid_login(name: &str, password: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 96 && valid_presented_password(password)
}

pub enum LoginStep {
    Factor(String),
    ConfirmEmail(String),
    IssueSession,
}

pub fn next_login_step(factor: Option<String>, email: Option<String>) -> LoginStep {
    match (factor, email) {
        (Some(flow_id), _) => LoginStep::Factor(flow_id),
        (None, Some(address)) => LoginStep::ConfirmEmail(address),
        (None, None) => LoginStep::IssueSession,
    }
}

#[derive(Debug)]
pub struct SessionRequest {
    pub user: i64,
    pub revision: i64,
    pub generation: i64,
    replace: Option<Vec<u8>>,
}

impl SessionRequest {
    pub fn authenticated(user: i64, revision: i64, generation: i64) -> Self {
        Self {
            user,
            revision,
            generation,
            replace: None,
        }
    }
    pub fn refresh(actor: &crate::Actor, digest: Vec<u8>) -> Self {
        Self {
            replace: Some(digest),
            ..Self::authenticated(actor.id, actor.revision, actor.password_generation)
        }
    }
    pub fn previous_session(&self) -> Option<&[u8]> {
        self.replace.as_deref()
    }
    pub fn first_authentication(&self) -> bool {
        self.replace.is_none()
    }
}

pub const FACTOR_DIGITS: usize = 6;
pub const FACTOR_SECONDS: i64 = 30;
pub const FACTOR_LIMIT: i64 = 6;

pub enum Verification {
    Factor,
    Email,
}

pub fn is_factor_code(code: &str) -> bool {
    code.len() == FACTOR_DIGITS
}

pub fn verification(flow: &str, code: &str) -> Option<Verification> {
    if !crate::registration::valid_code(flow) {
        return None;
    }
    if is_factor_code(code) {
        Some(Verification::Factor)
    } else {
        crate::registration::valid_code(code).then_some(Verification::Email)
    }
}

pub fn email_fallback(name: &str) -> bool {
    name.contains('@')
}
pub const LOGIN_LIMIT: i64 = 20;
pub const REAUTH_LIMIT: i64 = 5;

pub struct Login {
    pub id: i64,
    pub revision: i64,
    pub verifier: String,
    pub password_generation: i64,
    pub verified_email: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_short_circuit_in_login_order() {
        let email = || Some("user@example.invalid".to_owned());
        assert!(matches!(
            next_login_step(Some("synthetic-flow".into()), email()),
            LoginStep::Factor(flow) if flow == "synthetic-flow"
        ));
        assert!(matches!(
            next_login_step(None, email()),
            LoginStep::ConfirmEmail(address) if address == "user@example.invalid"
        ));
        assert!(matches!(
            next_login_step(None, None),
            LoginStep::IssueSession
        ));
    }
}
