pub fn domain_ok(s: &str) -> bool {
    s.len() <= 253
        && s.contains('.')
        && s.split('.').all(|p| {
            (1..=63).contains(&p.len())
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

pub fn normalize_domain(raw: &str) -> Option<String> {
    let domain = raw.to_ascii_lowercase();
    domain_ok(&domain).then_some(domain)
}

pub fn address(raw: &str, plus_domains: &std::collections::BTreeSet<String>) -> Option<String> {
    if raw.len() > 96 {
        return None;
    }
    let folded = raw.to_ascii_lowercase();
    let (mut local, domain) = folded.split_once('@')?;
    if !domain_ok(domain)
        || local.len() > 64
        || !local
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".+-_".contains(&c))
    {
        return None;
    }
    if plus_domains.contains(domain)
        && let Some((base, _)) = local.split_once('+')
    {
        local = base;
    }
    if local.is_empty() || local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return None;
    }
    Some(format!("{local}@{domain}"))
}

pub fn accepts_domain(
    address: &str,
    allowed: &std::collections::BTreeSet<String>,
    blocked: &std::collections::BTreeSet<String>,
) -> bool {
    address.split_once('@').is_some_and(|(_, domain)| {
        !blocked.contains(domain) && (allowed.is_empty() || allowed.contains(domain))
    })
}

/// Administrator-created accounts are named locally. The external namespace is reserved.
pub fn valid_local_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && !name.starts_with("external-")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

use std::collections::BTreeSet;

#[derive(Default)]
pub struct Domains {
    pub allowed: BTreeSet<String>,
    pub blocked: BTreeSet<String>,
    pub plus: BTreeSet<String>,
    pub limit: Option<u32>,
}
impl Domains {
    pub fn admits_user(current_users: i64, limit: u32) -> bool {
        current_users < i64::from(limit)
    }

    pub fn valid(&self) -> bool {
        self.limit != Some(0)
            && self
                .allowed
                .iter()
                .chain(&self.blocked)
                .chain(&self.plus)
                .all(|d| domain_ok(d))
    }
    pub fn normalize(&self, raw: &str) -> Option<String> {
        address(raw, &self.plus)
    }
    pub fn accepts(&self, address: &str) -> bool {
        accepts_domain(address, &self.allowed, &self.blocked)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Register,
    Reset,
}

#[derive(Clone, Copy)]
pub enum Challenge {
    Registration(Purpose),
    Login { generation: i64 },
    Bind { user: i64, generation: i64 },
    Notify { user: i64, generation: i64 },
}

impl Challenge {
    pub const LIFETIME_MINUTES: i32 = 10;
    pub const RESEND_SECONDS: i32 = 60;

    pub fn name(self) -> &'static str {
        match self {
            Self::Registration(Purpose::Register) => "register",
            Self::Registration(Purpose::Reset) => "reset",
            Self::Login { .. } => "login",
            Self::Bind { .. } => "bind",
            Self::Notify { .. } => "notify",
        }
    }
    pub fn owner(self) -> Option<i64> {
        match self {
            Self::Bind { user, .. } | Self::Notify { user, .. } => Some(user),
            _ => None,
        }
    }
    pub fn generation(self) -> Option<i64> {
        match self {
            Self::Bind { generation, .. }
            | Self::Notify { generation, .. }
            | Self::Login { generation } => Some(generation),
            _ => None,
        }
    }
    pub fn requires_account(self) -> bool {
        !matches!(self, Self::Registration(Purpose::Register))
    }

    pub fn requires_unused_address(self) -> bool {
        matches!(
            self,
            Self::Registration(Purpose::Register) | Self::Bind { .. }
        )
    }

    pub fn must_issue(self) -> bool {
        matches!(self, Self::Login { .. } | Self::Notify { .. })
    }
}

pub fn valid_code(value: &str) -> bool {
    value.len() == 64
}
pub fn binding_requires_password(presented: &str, can_complete: bool) -> bool {
    !presented.is_empty() || !can_complete
}
pub fn valid_profile(
    display: &str,
    avatar: Option<&str>,
    valid_url: impl FnOnce(&str) -> bool,
) -> bool {
    !display.chars().any(char::is_control)
        && !display.trim().is_empty()
        && display.trim().len() <= 128
        && avatar.is_none_or(|s| {
            s.is_empty() || s.len() <= 512 && s.starts_with("https://") && valid_url(s)
        })
}
