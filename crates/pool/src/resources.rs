/// The same schedule edit is used to plan a batch and to apply its snapshot.
pub struct Scheduling {
    pub enabled: Option<bool>,
    pub ceiling: Option<i32>,
}

impl Scheduling {
    pub fn valid(&self) -> bool {
        self.ceiling.is_none_or(|ceiling| ceiling >= 0)
            && (self.enabled.is_some() || self.ceiling.is_some())
    }

    pub fn allows_shadow(&self) -> bool {
        self.ceiling.is_none()
    }
}

pub enum ImportDecision {
    Unchanged,
    Conflict,
    InvalidGroup,
    CreateDisabled,
}

impl ImportDecision {
    pub fn decide(existing_matches: Option<bool>, name_taken: bool, bad_group: bool) -> Self {
        match existing_matches {
            Some(true) => Self::Unchanged,
            Some(false) => Self::Conflict,
            None if name_taken => Self::Conflict,
            None if bad_group => Self::InvalidGroup,
            None => Self::CreateDisabled,
        }
    }

    pub const fn label(&self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::Conflict => "conflict",
            Self::InvalidGroup => "invalid_group",
            Self::CreateDisabled => "create_disabled",
        }
    }
}

pub fn can_authorize(
    enabled: bool,
    direct: bool,
    has_parent: bool,
    platform_matches: bool,
) -> bool {
    enabled && !direct && !has_parent && platform_matches
}

pub fn can_shadow(parent_is_root: bool, groups_in_parent_scope: bool) -> bool {
    parent_is_root && groups_in_parent_scope
}

pub fn can_sync_models(
    requested: &[String],
    proposed: Option<&[String]>,
    sample_matches: bool,
    sample_is_fresh: bool,
    healthy_and_idle: bool,
    directory_ok: bool,
) -> bool {
    proposed == Some(requested)
        && sample_matches
        && sample_is_fresh
        && healthy_and_idle
        && directory_ok
}

pub mod checks;
pub mod proxies;

pub fn covers_groups(configured: &[i64], requested: &[i64]) -> bool {
    !requested.is_empty() && requested.iter().all(|group| configured.contains(group))
}

#[derive(Debug, PartialEq, Eq)]
pub enum EgressError {
    Denied,
    Unavailable,
}

pub struct Egress<'a, P> {
    pub transport: &'a P,
    pub groups: &'a [i64],
    pub active: bool,
    pub fallback: Option<&'a str>,
}

/// The configured fallback applies only to configured routes. A stored
/// route carries its own expiry and fallback.
pub fn route_egress<'a, P>(
    transport: &'a str,
    stored_route: Option<(bool, Option<&'a str>)>,
    groups: &[i64],
    lookup: impl Fn(&str) -> Option<Egress<'a, P>>,
) -> Result<(&'a str, &'a P), EgressError> {
    let primary = lookup(transport).ok_or(EgressError::Denied)?;
    if !covers_groups(primary.groups, groups) {
        return Err(EgressError::Denied);
    }
    let (route_active, fallback) = stored_route.unwrap_or((true, primary.fallback));
    if primary.active && route_active {
        return Ok((transport, primary.transport));
    }
    let fallback = fallback.ok_or(EgressError::Unavailable)?;
    let backup = lookup(fallback).ok_or(EgressError::Unavailable)?;
    if backup.active && covers_groups(backup.groups, groups) {
        Ok((fallback, backup.transport))
    } else {
        Err(EgressError::Unavailable)
    }
}

/// A cohort is keyed by the physical authorization owner, including for shadows.
pub fn bridge_transport<'a>(
    explicit: Option<&str>,
    platform: Option<&str>,
    direct: bool,
    owner: i64,
    transport: &'a str,
    percent: u8,
) -> Option<&'a str> {
    (explicit.is_none()
        && platform == Some("openai")
        && !direct
        && owner.rem_euclid(100) < i64::from(percent))
    .then_some(transport)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_egress_uses_its_own_fallback_and_checks_every_group() {
        let proxy = |name: &str| match name {
            "primary" => Some(Egress {
                transport: &1,
                groups: &[1, 2],
                active: true,
                fallback: Some("configured"),
            }),
            "configured" => Some(Egress {
                transport: &2,
                groups: &[1, 2],
                active: true,
                fallback: None,
            }),
            "stored" => Some(Egress {
                transport: &3,
                groups: &[1],
                active: true,
                fallback: None,
            }),
            _ => None,
        };
        assert_eq!(
            route_egress("primary", None, &[1, 2], proxy),
            Ok(("primary", &1))
        );
        assert_eq!(
            route_egress("primary", Some((false, None)), &[1], proxy),
            Err(EgressError::Unavailable)
        );
        assert_eq!(
            route_egress("primary", Some((false, Some("stored"))), &[1], proxy),
            Ok(("stored", &3))
        );
        assert_eq!(
            route_egress("primary", Some((false, Some("stored"))), &[1, 2], proxy),
            Err(EgressError::Unavailable)
        );
        assert_eq!(
            route_egress("primary", None, &[3], proxy),
            Err(EgressError::Denied)
        );
    }
}

pub fn valid_group_models(
    mixed: bool,
    platform: Option<&str>,
    models: &[String],
    display_upstream: &[String],
    adapters: &std::collections::BTreeMap<String, String>,
    adapter_model: impl Fn(&str, &str) -> bool,
) -> bool {
    (mixed || adapters.is_empty())
        && !models.is_empty()
        && display_upstream.iter().all(|model| models.contains(model))
        && adapters.iter().all(|(name, adapter)| {
            models.contains(name)
                && matches!(
                    (platform, adapter.as_str()),
                    (Some("claude"), "antigravity" | "bedrock") | (Some("gemini"), "antigravity")
                )
                && adapter_model(adapter, name)
        })
}
