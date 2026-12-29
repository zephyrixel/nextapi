use crate::{Health, Revision, Route};
use core_types::{AccountId, Amount, CallId, InstantUtc};
use inference::{Gap, Target};

pub enum Margin {
    NotRequired,
    Unknown,
    Comparable {
        revenue: Amount,
        cost: Amount,
        minimum: Amount,
    },
}

pub struct Facts {
    pub at: InstantUtc,
    pub revision: Revision,
    pub enabled: bool,
    pub privacy_allowed: bool,
    pub access_allowed: bool,
    pub proxy_available: bool,
    pub quota_remaining: bool,
    pub gap: Option<Gap>,
    pub health: Vec<Health>,
}

pub enum Exclusion {
    Capability(Gap),
    Privacy,
    Access,
    Disabled,
    Cooling,
    Proxy,
    Quota,
    UnknownMargin,
    InsufficientMargin,
}

pub struct RankFactors {
    pub preferred: bool,
    pub priority: u32,
    pub in_use: u32,
    pub limit: u32,
    pub penalty: u32,
    pub last_used: Option<InstantUtc>,
    pub tie_break: u64,
}

pub struct Samples {
    pub at: InstantUtc,
    pub accounts: Vec<(AccountId, RankFactors)>,
}

pub struct Eligible(pub Vec<Target>);
pub struct Candidates(pub Vec<(Target, RankFactors)>);
pub struct Decision {
    pub rule: u64,
    pub revision: Revision,
    pub candidates: Candidates,
    pub exclusions: Vec<(AccountId, Exclusion)>,
}

pub fn check(_target: &Target, _facts: &Facts, _margin: Margin) -> Result<(), Exclusion> {
    todo!()
}

pub fn rank(_route: &Route, _eligible: Eligible, _load: &Samples, _call: CallId) -> Candidates {
    todo!()
}
