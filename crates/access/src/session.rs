#[derive(Clone, Copy)]
pub struct ConsolePolicy {
    pub admin_only: bool,
    pub exempt_admin_control: bool,
}

impl ConsolePolicy {
    pub fn throttle(self, actor: &crate::Actor) -> Result<bool, crate::Denial> {
        if !actor.admin && self.admin_only {
            return Err(crate::Denial::OutsideScope);
        }
        Ok(!actor.admin || !self.exempt_admin_control)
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
    pub generation: Option<i64>,
    pub replace: Option<Vec<u8>>,
}
