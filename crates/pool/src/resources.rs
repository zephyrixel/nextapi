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
