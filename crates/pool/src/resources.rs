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

pub fn valid_fallback(model: &str, has_default_route: bool, has_active_price: bool) -> bool {
    model != "default" && !has_default_route && has_active_price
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
