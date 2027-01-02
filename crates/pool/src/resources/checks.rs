#[derive(Clone, Copy)]
pub enum Mode {
    Probe,
    Refresh,
    Scheduled,
}

impl Mode {
    pub fn origin(self) -> &'static str {
        match self {
            Self::Probe => "manual",
            Self::Refresh => "refresh",
            Self::Scheduled => "scheduled",
        }
    }
}

pub const DIRECT_MIN_SECONDS: i64 = 30;
pub const ROTATION_LEAD_SECONDS: i64 = 120;

pub enum Probe {
    Expired,
    Direct,
    CheckThenRotateIfRevoked,
    Rotate,
}

pub fn probe(mode: Mode, direct: bool, remaining_milliseconds: i64) -> Probe {
    if direct {
        if remaining_milliseconds <= DIRECT_MIN_SECONDS * 1000 {
            Probe::Expired
        } else {
            Probe::Direct
        }
    } else if !matches!(mode, Mode::Refresh)
        && remaining_milliseconds > ROTATION_LEAD_SECONDS * 1000
    {
        Probe::CheckThenRotateIfRevoked
    } else {
        Probe::Rotate
    }
}

#[derive(Clone, Copy)]
pub enum Health {
    Healthy,
    Revoked,
    Limited,
    Denied,
    Unavailable,
}

impl Health {
    pub fn name(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Revoked => "revoked",
            Self::Limited => "limited",
            Self::Denied => "denied",
            Self::Unavailable => "unavailable",
        }
    }

    pub fn schedule(self) -> Schedule {
        match self {
            Self::Revoked => Schedule::Stop,
            Self::Healthy => Schedule::BeforeExpiry,
            _ => Schedule::AfterFailure,
        }
    }
}

pub enum Schedule {
    Stop,
    BeforeExpiry,
    AfterFailure,
}

pub const MIN_CHECK_SECONDS: i32 = 30;
pub const DEFAULT_CHECK_SECONDS: i32 = 600;
pub const FAILURE_RECHECK_SECONDS: i32 = 120;

pub enum Pause {
    Permission,
    Limited(u32),
    Unavailable(u32),
}

impl Pause {
    pub fn limited(seconds: Option<u32>) -> Self {
        Self::Limited(seconds.unwrap_or(30))
    }

    pub fn unavailable(seconds: Option<u32>) -> Self {
        Self::Unavailable(seconds.unwrap_or(30))
    }
}

pub enum FailureAction {
    Keep,
    Pause(Pause),
    Recheck,
}

pub fn after_failure(evidence: inference::failure::Evidence, search: bool) -> FailureAction {
    use inference::failure::Evidence::*;
    if search {
        return FailureAction::Keep;
    }
    match evidence {
        ModelPermission => FailureAction::Pause(Pause::Permission),
        RateLimited(seconds) => FailureAction::Pause(Pause::limited(seconds)),
        Unavailable(seconds) => FailureAction::Pause(Pause::unavailable(seconds)),
        Timeout => FailureAction::Pause(Pause::unavailable(None)),
        AuthorizationRejected => FailureAction::Recheck,
        _ => FailureAction::Keep,
    }
}

pub struct ModelPause {
    pub model: String,
    pub reason: String,
    pub retry_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub struct Status {
    pub health: String,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub checked_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub fn valid_batch(ids: &[core_types::AccountId]) -> bool {
    (1..=16).contains(&ids.len())
        && ids.iter().collect::<std::collections::BTreeSet<_>>().len() == ids.len()
}
pub fn can_bind_direct(enabled: bool, direct: bool, same_platform: bool) -> bool {
    enabled && direct && same_platform
}

pub struct Sample {
    pub at: chrono::DateTime<chrono::Utc>,
    pub origin: String,
    pub status: String,
    pub duration_ms: i32,
    pub proxy: Option<String>,
    pub directory: String,
    pub source: Option<String>,
    pub quota_unit: Option<String>,
    pub quota_value: Option<String>,
    pub remaining: Option<i32>,
    pub resets_at: Option<chrono::DateTime<chrono::Utc>>,
    pub fresh: bool,
}

pub struct Monitor {
    pub candidate_revision: i64,
    pub snapshot_revision: Option<i64>,
    pub rebuilt_at: Option<chrono::DateTime<chrono::Utc>>,
    pub proxy: Option<String>,
    pub seconds: Option<i32>,
    pub paused_until: Option<chrono::DateTime<chrono::Utc>>,
    pub next: Option<chrono::DateTime<chrono::Utc>>,
    pub applied: Option<Vec<String>>,
    pub proposed: Option<Vec<String>>,
    pub sampled: Option<chrono::DateTime<chrono::Utc>>,
    pub revision: i64,
    pub groups: Vec<i64>,
}

pub struct ProxyOption {
    pub name: String,
    pub active: String,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
}
pub struct Report {
    pub plan: Monitor,
    pub samples: Vec<Sample>,
    pub proxies: Vec<ProxyOption>,
}
pub fn valid_policy(accounts: usize, seconds: Option<i32>) -> bool {
    (1..=100).contains(&accounts) && seconds.is_none_or(|s| (60..=600).contains(&s))
}
