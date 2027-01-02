//! The same facts produce the same decision for an inline or a background scan.
use crate::chat::Invocation;
use core_types::{GroupId, InstantUtc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Block,
    Observe,
}

impl Mode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "block" => Some(Self::Block),
            "observe" => Some(Self::Observe),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Block => "block",
            Self::Observe => "observe",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    Overload,
    Unsupported,
    Detector,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModerationDecision {
    Allow,
    Block,
    Observe,
    Review,
    Unknown(Unavailable),
}

impl ModerationDecision {
    /// Apply the final decision, which may differ from recorded evidence in observe mode.
    pub fn admit(self) -> Result<(), crate::invoke::Rejection> {
        use crate::invoke::Rejection;
        match self {
            Self::Allow | Self::Observe => Ok(()),
            Self::Block => Err(Rejection::Forbidden),
            Self::Review | Self::Unknown(Unavailable::Unsupported) => Err(Rejection::Unsatisfied),
            Self::Unknown(Unavailable::Overload) => Err(Rejection::Capacity),
            Self::Unknown(Unavailable::Detector) => Err(Rejection::Upstream),
        }
    }

    pub fn notifiable(self) -> bool {
        matches!(self, Self::Block | Self::Observe)
    }

    pub fn outcome(self) -> &'static str {
        match self {
            Self::Allow => "pass",
            Self::Block => "blocked",
            Self::Observe => "observed",
            Self::Review | Self::Unknown(_) => "error",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Screening {
    Skip,
    Deny,
    Inline,
    Background,
}

pub struct Subject<'a> {
    pub invocation: &'a Invocation,
    pub account: Option<i64>,
    pub blocked: bool,
    pub exempt: bool,
}

pub struct Policy {
    pub group: GroupId,
    pub mode: Mode,
    pub threshold: i32,
    pub sample_bps: i32,
    pub excluded: Vec<i64>,
    pub scan_images: bool,
}

pub struct Configuration {
    pub policy: Policy,
    pub detector: Option<String>,
    pub model: Option<String>,
    pub recent_turns: i32,
    pub strikes: i32,
    pub ban_minutes: i32,
    pub session_minutes: i32,
    pub retention_days: i32,
    pub notify: bool,
    pub keyword_count: i32,
}

impl Configuration {
    pub fn probe_target(&self) -> Result<Option<(&str, &str)>, InvalidPolicy> {
        match (self.detector.as_deref(), self.model.as_deref()) {
            (Some(name), Some(model)) if self.policy.mode != Mode::Off => Ok(Some((name, model))),
            (Some(_), Some(_)) | (None, None) => Ok(None),
            _ => Err(InvalidPolicy::Invalid),
        }
    }
}

pub const PROBE_LIMIT: i64 = 5;
pub const MAX_PREVIEW_BYTES: usize = 16 * 1024;
pub const MAX_EVENTS: usize = 100;

pub struct EventSelection {
    pub group: i64,
    pub user: Option<i64>,
    pub outcome: Option<String>,
    pub before: Option<InstantUtc>,
    pub ids: Vec<i64>,
}

pub struct RecordedEvent {
    pub id: i64,
    pub group_id: i64,
    pub user_id: i64,
    pub grant_id: i64,
    pub revision: i64,
    pub call_id: i64,
    pub kind: String,
    pub outcome: String,
    pub score: Option<i32>,
    pub created_at: String,
    pub expires_at: String,
    pub reversed: bool,
    pub session: bool,
}

pub struct Review {
    pub group: i64,
    pub events: Vec<i64>,
    pub action: ReviewAction,
    pub reason: String,
}

impl Review {
    pub fn new(
        group: i64,
        events: Vec<i64>,
        action: &str,
        reason: String,
        minutes: Option<i32>,
    ) -> Option<Self> {
        let action = ReviewAction::parse(action, minutes, events.len(), &reason)?;
        Some(Self {
            group,
            events,
            action,
            reason,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: &'static str,
    pub decision: ModerationDecision,
    pub score: Option<i32>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Assessment {
    pub decision: ModerationDecision,
    pub events: Vec<Event>,
}

impl Assessment {
    fn single(kind: &'static str, decision: ModerationDecision) -> Self {
        Self {
            decision,
            events: vec![Event {
                kind,
                decision,
                score: None,
            }],
        }
    }
}

pub struct Input<'a> {
    pub text: &'a str,
    pub image: Option<&'a str>,
    pub words: &'a [String],
}

pub enum Sample<'a> {
    Text(&'a str),
    Image(&'a str),
}

impl Policy {
    pub fn screen(&self, subject: Subject<'_>, sample: u16) -> Screening {
        if subject.invocation.group != self.group {
            return Screening::Deny;
        }
        if self.mode == Mode::Off {
            return Screening::Skip;
        }
        if subject.blocked {
            return Screening::Deny;
        }
        if subject.exempt
            || subject
                .account
                .is_some_and(|id| self.excluded.contains(&id))
            || i32::from(sample) >= self.sample_bps
        {
            return Screening::Skip;
        }
        match self.mode {
            Mode::Block => Screening::Inline,
            Mode::Observe => Screening::Background,
            Mode::Off => Screening::Skip,
        }
    }

    pub fn refusal(&self, subject: Subject<'_>) -> Option<Event> {
        if self.mode == Mode::Off || subject.invocation.group != self.group {
            return None;
        }
        let decision = if subject.exempt {
            ModerationDecision::Observe
        } else {
            self.hit()
        };
        Some(Event {
            kind: "provider",
            decision,
            score: None,
        })
    }

    pub fn overload(&self) -> Assessment {
        let mut result = Assessment::single(
            "overload",
            ModerationDecision::Unknown(Unavailable::Overload),
        );
        if self.mode == Mode::Observe {
            result.decision = ModerationDecision::Observe;
        }
        result
    }

    fn hit(&self) -> ModerationDecision {
        match self.mode {
            Mode::Observe => ModerationDecision::Observe,
            Mode::Block => ModerationDecision::Block,
            Mode::Off => ModerationDecision::Allow,
        }
    }

    pub async fn inspect<'a, F: Future<Output = Result<i32, Unavailable>> + Send>(
        &self,
        input: Input<'a>,
        has_detector: bool,
        detect: impl Fn(Sample<'a>) -> F,
    ) -> Assessment {
        use ModerationDecision::*;
        if matches(input.text, input.words).next().is_some() {
            return Assessment::single("keyword", self.hit());
        }
        if input.image.is_some() && !self.scan_images {
            return Assessment::single("unavailable", Review);
        }
        if !has_detector {
            return if input.words.is_empty() || input.image.is_some() {
                Assessment::single("unavailable", Unknown(Unavailable::Unsupported))
            } else {
                Assessment::single("keyword", Allow)
            };
        }
        let mut result = Assessment {
            decision: Allow,
            events: Vec::new(),
        };
        let text = (!input.text.is_empty()).then_some(("text", Sample::Text(input.text)));
        let image = input.image.map(|image| ("image", Sample::Image(image)));
        for (kind, sample) in text.into_iter().chain(image) {
            let score = match detect(sample).await {
                Ok(score) => score,
                Err(reason) => {
                    result.decision = Unknown(reason);
                    result.events.push(Event {
                        kind: "unavailable",
                        decision: result.decision,
                        score: None,
                    });
                    return result;
                }
            };
            let decision = if score >= self.threshold {
                self.hit()
            } else {
                Allow
            };
            result.events.push(Event {
                kind,
                decision,
                score: Some(score),
            });
            if decision != Allow {
                result.decision = decision;
            }
        }
        result
    }
}

pub fn matches<'a>(text: &str, words: &'a [String]) -> impl Iterator<Item = u32> + 'a {
    let normalized = text.to_lowercase();
    words
        .iter()
        .enumerate()
        .filter(move |(_, word)| normalized.contains(*word))
        .map(|(i, _)| i as u32)
}

#[derive(Debug, PartialEq, Eq)]
pub enum InvalidPolicy {
    Invalid,
    MissingWord,
    Unsupported,
}

impl Policy {
    pub fn validate(&self, words: usize, detector: Option<bool>) -> Result<(), InvalidPolicy> {
        if self.excluded.len() > 100
            || !(1..=10000).contains(&self.threshold)
            || !(0..=10000).contains(&self.sample_bps)
        {
            return Err(InvalidPolicy::Invalid);
        }
        match (self.mode, detector) {
            (Mode::Off, _) => Ok(()),
            (_, None) if words == 0 || self.scan_images => Err(InvalidPolicy::Invalid),
            (_, Some(false)) if self.scan_images => Err(InvalidPolicy::Unsupported),
            _ => Ok(()),
        }
    }

    pub fn edit_words(
        mut words: Vec<String>,
        replace: Option<Vec<String>>,
        remove: Option<u32>,
    ) -> Result<Option<Vec<String>>, InvalidPolicy> {
        match (replace, remove) {
            (None, None) => return Ok(None),
            (Some(_), Some(_)) => return Err(InvalidPolicy::Invalid),
            (Some(values), None) => {
                words = values
                    .into_iter()
                    .map(|w| w.trim().to_lowercase())
                    .collect()
            }
            (None, Some(index)) => {
                if index as usize >= words.len() {
                    return Err(InvalidPolicy::MissingWord);
                }
                words.remove(index as usize);
            }
        }
        if words.len() > 256 || words.iter().any(|v| v.is_empty() || v.len() > 128) {
            return Err(InvalidPolicy::Invalid);
        }
        words.sort();
        words.dedup();
        Ok(Some(words))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewAction {
    Purge,
    Reverse,
    Unblock,
    Exempt(i32),
}

impl ReviewAction {
    pub fn parse(name: &str, minutes: Option<i32>, count: usize, reason: &str) -> Option<Self> {
        if !(1..=MAX_EVENTS).contains(&count)
            || reason.is_empty()
            || !reason.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        {
            return None;
        }
        match name {
            "purge" => Some(Self::Purge),
            "reverse" => Some(Self::Reverse),
            "unblock" => Some(Self::Unblock),
            "exempt" => Some(Self::Exempt(minutes.filter(|n| (1..=1440).contains(n))?)),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Purge => "purge",
            Self::Reverse => "reverse",
            Self::Unblock => "unblock",
            Self::Exempt(_) => "exempt",
        }
    }
}

impl Configuration {
    /// An omitted word list preserves both the encrypted value and the stored count.
    pub fn update_words(
        &mut self,
        current_count: i32,
        previous: Vec<String>,
        replace: Option<Vec<String>>,
        remove: Option<u32>,
    ) -> Result<Option<Vec<String>>, InvalidPolicy> {
        let edit = Policy::edit_words(previous, replace, remove)?;
        self.keyword_count = edit
            .as_ref()
            .map_or(current_count, |words| words.len() as i32);
        Ok(edit)
    }

    pub fn validate_detector(&self, images: Option<bool>) -> Result<(), InvalidPolicy> {
        self.policy.validate(self.keyword_count as usize, images)
    }
}

pub struct Guard {
    pub config: Configuration,
    pub revision: i64,
    pub sealed: Option<Vec<u8>>,
    pub blocked: bool,
    pub exempt: bool,
}
