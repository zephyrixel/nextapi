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
