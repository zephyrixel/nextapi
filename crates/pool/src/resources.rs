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

pub fn identifier(value: &str) -> bool {
    (1..=80).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub fn valid_shadow(dimension: &str, groups: usize) -> bool {
    identifier(dimension) && dimension != "primary" && valid_batch_size(groups)
}

pub fn valid_batch_size(size: usize) -> bool {
    (1..=100).contains(&size)
}

pub fn local_platform(name: &str) -> bool {
    matches!(name, "simulated" | "compatible")
}

pub fn access_mode(platform: &str, direct: bool) -> &'static str {
    if local_platform(platform) {
        "local"
    } else if direct {
        "direct"
    } else {
        "oauth"
    }
}

#[derive(Default)]
pub struct Platform {
    pub local: bool,
    pub oauth: bool,
    pub direct: bool,
}
impl Platform {
    pub fn account(
        &self,
        platform: &str,
        mode: &str,
        has_parent: bool,
        has_proxy: bool,
        groups: usize,
    ) -> Option<bool> {
        if has_parent || has_proxy || groups == 0 {
            return None;
        }
        match mode {
            "local" if self.local && local_platform(platform) => Some(false),
            "oauth" if self.oauth => Some(false),
            "direct" if self.direct => Some(true),
            _ => None,
        }
    }
    pub fn group(&self, name: Option<String>) -> Option<String> {
        if self.local {
            Some(name.unwrap_or_else(|| "simulated".into()))
        } else if self.oauth || self.direct {
            name
        } else {
            None
        }
    }
}
