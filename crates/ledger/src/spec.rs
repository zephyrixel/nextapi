use crate::{Dimension, PricingError, Unit, Usage};

/// An indivisible call quantity. Only these combinations can be quoted,
/// persisted or settled. Counts are exact integers in the declared unit.
/// Durations round up once, at the precision of that unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeterSpec {
    dimension: &'static Dimension,
    name: &'static str,
    unit: Unit,
}

impl MeterSpec {
    const fn new(dimension: &'static Dimension, name: &'static str, unit: Unit) -> Self {
        Self {
            dimension,
            name,
            unit,
        }
    }

    pub const TOKENS: Self = Self::new(&Dimension::TotalTokens, "total_tokens", Unit::Tokens);
    pub const IMAGES: Self = Self::new(&Dimension::ImageCount, "images", Unit::Images);
    pub const CACHE: Self = Self::new(
        &Dimension::CacheStorage,
        "cache_storage",
        Unit::TokenSeconds,
    );
    pub const SEARCH: Self = Self::new(&Dimension::SearchSuccess, "search_success", Unit::Requests);
    pub const SPEECH: Self = Self::new(&Dimension::Speech, "speech", Unit::Characters);
    pub const AUDIO: Self = Self::new(&Dimension::Audio, "audio", Unit::Milliseconds);
    pub const REALTIME_AUDIO: Self = Self::new(
        &Dimension::RealtimeAudio,
        "realtime_audio",
        Unit::Milliseconds,
    );
    pub const VIDEO: Self = Self::new(&Dimension::VideoDuration, "video", Unit::Milliseconds);
    pub const VIDEO_480: Self = Self::new(
        &Dimension::Video { height: 480 },
        "video_480p",
        Unit::Seconds,
    );
    pub const VIDEO_720: Self = Self::new(
        &Dimension::Video { height: 720 },
        "video_720p",
        Unit::Seconds,
    );
    pub const VIDEO_1080: Self = Self::new(
        &Dimension::Video { height: 1080 },
        "video_1080p",
        Unit::Seconds,
    );
    pub const VIDEO_TOKENS: Self = Self::new(&Dimension::VideoTokens, "video_tokens", Unit::Tokens);
    pub const REALTIME: Self = Self::new(&Dimension::Realtime, "realtime", Unit::Seconds);

    const ALL: [Self; 13] = [
        Self::TOKENS,
        Self::IMAGES,
        Self::CACHE,
        Self::SEARCH,
        Self::SPEECH,
        Self::AUDIO,
        Self::REALTIME_AUDIO,
        Self::VIDEO,
        Self::VIDEO_480,
        Self::VIDEO_720,
        Self::VIDEO_1080,
        Self::VIDEO_TOKENS,
        Self::REALTIME,
    ];

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name == name)
    }

    pub fn name(self) -> &'static str {
        self.name
    }

    pub fn dimension(self) -> &'static Dimension {
        self.dimension
    }

    pub fn unit(self) -> Unit {
        self.unit
    }

    /// Historical observations use a shorter name for aggregate tokens.
    pub fn evidence(self) -> &'static str {
        if self == Self::TOKENS {
            "tokens"
        } else {
            self.name
        }
    }

    pub fn duration(self, ticks: u64, ticks_per_second: u64) -> Option<u32> {
        let scale = match self.unit {
            Unit::Seconds => 1,
            Unit::Milliseconds => 1000,
            _ => return None,
        };
        if ticks_per_second == 0 {
            return None;
        }
        u32::try_from((u128::from(ticks) * scale).div_ceil(u128::from(ticks_per_second))).ok()
    }

    pub fn validate(self, usage: &Usage) -> Result<(), PricingError> {
        if (self != Self::TOKENS
            && (usage.input.is_some()
                || usage.tier.is_some()
                || usage.cached_input.is_some()
                || usage.cache_written.is_some()))
            || (self == Self::SEARCH && usage.total != 1)
        {
            return Err(PricingError::InvalidRule);
        }
        Ok(())
    }
}

impl TryFrom<String> for MeterSpec {
    type Error = PricingError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::named(&name).ok_or(PricingError::InvalidRule)
    }
}

impl Unit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tokens => "token",
            Self::Images => "image",
            Self::Seconds => "second",
            Self::Milliseconds => "millisecond",
            Self::Characters => "character",
            Self::Requests => "request",
            Self::ByteSeconds => "byte_second",
            Self::TokenSeconds => "token_second",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantities_use_one_exact_unit_per_dimension() {
        for (i, meter) in MeterSpec::ALL.iter().enumerate() {
            assert!(meter.dimension.supports(&meter.unit));
            assert!(
                !MeterSpec::ALL[..i]
                    .iter()
                    .any(|other| other.name == meter.name
                        || other.dimension == meter.dimension
                        || other.evidence() == meter.evidence())
            );
            let mut usage = Usage {
                total: 1,
                tier: None,
                input: None,
                cached_input: None,
                cache_written: None,
            };
            assert!(meter.validate(&usage).is_ok());
            for n in [0, 2, u32::MAX] {
                usage.total = n;
                assert_eq!(meter.validate(&usage).is_err(), *meter == MeterSpec::SEARCH);
            }
            usage.total = 1;
            usage.input = Some(0);
            assert_eq!(meter.validate(&usage).is_ok(), *meter == MeterSpec::TOKENS);
        }
    }

    #[test]
    fn round_up_once_in_the_declared_unit() {
        for (ticks, ms, seconds) in [
            (0, 0, 0),
            (1, 1, 1),
            (1000, 1, 1),
            (1001, 2, 1),
            (1_000_000, 1000, 1),
            (1_000_001, 1001, 2),
        ] {
            for meter in [
                MeterSpec::AUDIO,
                MeterSpec::REALTIME_AUDIO,
                MeterSpec::VIDEO,
            ] {
                assert_eq!(meter.duration(ticks, 1_000_000), Some(ms));
            }
            for meter in [MeterSpec::VIDEO_720, MeterSpec::REALTIME] {
                assert_eq!(meter.duration(ticks, 1_000_000), Some(seconds));
            }
        }
        assert_eq!(MeterSpec::TOKENS.duration(1, 1), None);
        assert_eq!(MeterSpec::VIDEO.duration(1, 0), None);
        assert_eq!(MeterSpec::VIDEO.duration(u64::MAX, 1), None);
    }
}
