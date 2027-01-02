use super::covers_groups;
use chrono::{DateTime, Utc};
use core_types::InstantUtc;
use std::collections::BTreeMap;

pub struct Route {
    pub id: i64,
    pub revision: i64,
    pub name: String,
    pub transport: String,
    pub fallback: Option<String>,
    pub expires_at: Option<InstantUtc>,
}

/// Even a malformed stored name must never fall through to a configured transport.
pub fn is_route(name: &str) -> bool {
    name.starts_with('@')
}

pub fn valid_transport(name: &str) -> bool {
    (1..=40).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

pub fn valid_name(name: &str) -> bool {
    name.len() <= 40 && name.strip_prefix('@').is_some_and(valid_transport)
}

pub type Directory = BTreeMap<String, Vec<i64>>;

pub fn groups<'a>(
    transport: &str,
    fallback: Option<&str>,
    available: impl Fn(&str) -> Option<&'a [i64]>,
) -> Option<&'a [i64]> {
    let groups = available(transport)?;
    if let Some(name) = fallback {
        let allowed = available(name)?;
        if name == transport || !groups.iter().all(|group| allowed.contains(group)) {
            return None;
        }
    }
    Some(groups)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bridge {
    transport: String,
    percent: u8,
}

impl Bridge {
    /// The cohort follows the physical authorization owner, including for shadows.
    pub fn select(
        &self,
        explicit: Option<&str>,
        platform: Option<&str>,
        direct: bool,
        owner: i64,
    ) -> Option<&str> {
        (explicit.is_none()
            && platform == Some("openai")
            && !direct
            && owner.rem_euclid(100) < i64::from(self.percent))
        .then_some(&self.transport)
    }
}

pub fn validate<'a>(
    transports: impl Iterator<Item = (&'a str, &'a Transport)>,
    bridge: Option<&Bridge>,
) -> Result<(), &'static str> {
    let directory: BTreeMap<_, _> = transports.collect();
    if bridge.is_some_and(|b| b.percent > 100 || !directory.contains_key(b.transport.as_str())) {
        return Err("invalid OpenAI bridge");
    }
    for (&name, policy) in &directory {
        if !valid_transport(name) || policy.groups.is_empty() {
            return Err("invalid proxy");
        }
        groups(name, policy.fallback.as_deref(), |key| {
            directory.get(key).map(|entry| entry.groups.as_slice())
        })
        .ok_or("invalid proxy fallback")?;
    }
    Ok(())
}

pub struct Quality {
    pub name: String,
    pub samples: i64,
    pub succeeded: i64,
    pub p95: Option<i32>,
    pub linked: Vec<i64>,
}

/// Compare sample fractions exactly. Break ties on latency, then name.
pub fn fastest(samples: Vec<Quality>) -> Option<String> {
    samples
        .into_iter()
        .filter(|q| q.succeeded > 0)
        .min_by(|a, b| {
            (i128::from(b.succeeded) * i128::from(a.samples))
                .cmp(&(i128::from(a.succeeded) * i128::from(b.samples)))
                .then_with(|| a.p95.cmp(&b.p95))
                .then_with(|| a.name.cmp(&b.name))
        })
        .map(|q| q.name)
}

pub enum Selection {
    Automatic,
    Named(String),
    None,
}
pub fn selection(proxy: Option<String>) -> Selection {
    match proxy {
        Some(name) if name == "*" => Selection::Automatic,
        Some(name) => Selection::Named(name),
        None => Selection::None,
    }
}

impl Route {
    pub fn allowed_groups<'a>(&self, directory: &'a Directory) -> Option<&'a [i64]> {
        if (self.id == 0) != (self.revision == 0) || !valid_name(&self.name) {
            return None;
        }
        groups(&self.transport, self.fallback.as_deref(), |name| {
            directory.get(name).map(Vec::as_slice)
        })
    }
}

/// Exit restrictions of the selected account.
pub struct Egress {
    pub proxy: Option<String>,
    pub groups: Vec<i64>,
}

/// The same name can be selected for a check, an import or an outbound request.
pub enum Target<'a> {
    Transport(&'a str),
    Route(Route),
}

#[derive(Debug, PartialEq, Eq)]
pub enum EgressError {
    Denied,
    Unavailable,
}

pub struct Transport {
    pub groups: Vec<i64>,
    pub expires_at: Option<DateTime<Utc>>,
    pub fallback: Option<String>,
}

impl Transport {
    fn live(&self, now: DateTime<Utc>) -> bool {
        self.expires_at.is_none_or(|at| at > now)
    }

    /// Automatic selection considers the transport itself, never its fallback.
    pub fn available(&self, now: DateTime<Utc>, groups: &[i64]) -> bool {
        self.live(now) && covers_groups(&self.groups, groups)
    }
}

impl Target<'_> {
    pub fn transport(&self) -> &str {
        match self {
            Self::Transport(name) => name,
            Self::Route(route) => &route.transport,
        }
    }

    /// A stored route overrides the configured fallback, even when it has none.
    pub fn resolve<'a>(
        &'a self,
        now: DateTime<Utc>,
        groups: &[i64],
        lookup: impl Fn(&str) -> Option<&'a Transport>,
    ) -> Result<&'a str, EgressError> {
        let name = self.transport();
        let primary = lookup(name).ok_or(EgressError::Denied)?;
        if !covers_groups(&primary.groups, groups) {
            return Err(EgressError::Denied);
        }
        let (active, fallback) = match self {
            Self::Transport(_) => (true, primary.fallback.as_deref()),
            Self::Route(route) => (
                route
                    .expires_at
                    .is_none_or(|at| at.as_micros() > now.timestamp_micros()),
                route.fallback.as_deref(),
            ),
        };
        if active && primary.live(now) {
            return Ok(name);
        }
        fallback
            .filter(|name| lookup(name).is_some_and(|p| p.available(now, groups)))
            .ok_or(EgressError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_egress_uses_its_own_fallback_and_checks_every_group() {
        let now = DateTime::from_timestamp_micros(100).unwrap();
        let expires = now + chrono::Duration::microseconds(1);
        let primary = Transport {
            groups: vec![1, 2],
            expires_at: Some(expires),
            fallback: Some("configured".into()),
        };
        let configured = Transport {
            groups: vec![1, 2],
            expires_at: None,
            fallback: None,
        };
        let backup = Transport {
            groups: vec![1],
            expires_at: None,
            fallback: None,
        };
        let proxy = |name: &str| match name {
            "primary" => Some(&primary),
            "configured" => Some(&configured),
            "stored" => Some(&backup),
            _ => None,
        };
        let direct = Target::Transport("primary");
        let stored = |fallback| {
            Target::Route(Route {
                id: 1,
                revision: 1,
                name: "@example".into(),
                transport: "primary".into(),
                fallback,
                expires_at: Some(InstantUtc::from_micros(now.timestamp_micros()).unwrap()),
            })
        };
        assert_eq!(direct.resolve(now, &[1, 2], proxy), Ok("primary"));
        assert!(!primary.available(expires, &[1]));
        assert_eq!(direct.resolve(expires, &[1], proxy), Ok("configured"));
        let no_fallback = stored(None);
        assert_eq!(
            no_fallback.resolve(now, &[1], proxy),
            Err(EgressError::Unavailable)
        );
        let route = stored(Some("stored".into()));
        assert_eq!(route.resolve(now, &[1], proxy), Ok("stored"));
        assert_eq!(
            route.resolve(now, &[1, 2], proxy),
            Err(EgressError::Unavailable)
        );
        assert_eq!(direct.resolve(now, &[3], proxy), Err(EgressError::Denied));
    }
}
