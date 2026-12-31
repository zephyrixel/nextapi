use core_types::AttemptId;
pub use inference::CallOperation;
use inference::MediaMeasurement;
use ledger::{Meter, MeterSpec};

/// Collected terminal evidence. Missing or contradictory usage is a review.
#[non_exhaustive]
pub struct Evidence {
    pub attempt: AttemptId,
    pub meter: Meter,
}

/// The only mapping from inference operations to accounting quantities.
pub fn spec(operation: CallOperation) -> MeterSpec {
    use CallOperation::*;
    match operation {
        Generate | VideoRead => MeterSpec::TOKENS,
        Image => MeterSpec::IMAGES,
        Cache => MeterSpec::CACHE,
        Search => MeterSpec::SEARCH,
        Synthesize => MeterSpec::SPEECH,
        Transcribe => MeterSpec::AUDIO,
        AudioTurn => MeterSpec::REALTIME_AUDIO,
        VoiceSession => MeterSpec::REALTIME,
        VideoDuration => MeterSpec::VIDEO,
        Video480 => MeterSpec::VIDEO_480,
        Video720 => MeterSpec::VIDEO_720,
        Video1080 => MeterSpec::VIDEO_1080,
        VideoTokens => MeterSpec::VIDEO_TOKENS,
    }
}

pub fn media_units(meter: MeterSpec, measurement: MediaMeasurement) -> Option<u32> {
    match measurement {
        MediaMeasurement::Characters(n) => (meter.unit() == ledger::Unit::Characters).then_some(n),
        MediaMeasurement::Elapsed {
            ticks,
            ticks_per_second,
        } => meter.duration(ticks, ticks_per_second),
    }
}

pub fn usage(value: crate::chat::Usage) -> ::ledger::Usage {
    ::ledger::Usage {
        tier: value.tier.map(|tier| tier.as_str().to_owned()),
        total: value.total,
        input: value.input,
        cached_input: value.cached_input,
        cache_written: value.cache_written,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CallOperation::*;

    #[test]
    fn media_measurements_follow_the_frozen_unit() {
        use MediaMeasurement::{Characters, Elapsed};
        let audio = Elapsed {
            ticks: 50,
            ticks_per_second: 48_000,
        };
        assert_eq!(media_units(spec(AudioTurn), audio), Some(2));
        assert_eq!(media_units(spec(VoiceSession), audio), Some(1));
        let video = Elapsed {
            ticks: 90_001,
            ticks_per_second: 90_000,
        };
        assert_eq!(media_units(spec(VideoDuration), video), Some(1001));
        assert_eq!(media_units(spec(Video720), video), Some(2));
        assert_eq!(media_units(spec(VideoTokens), video), None);
        assert_eq!(media_units(spec(Synthesize), Characters(4)), Some(4));
        assert_eq!(media_units(spec(Transcribe), Characters(4)), None);
    }

    #[test]
    fn operation_contracts_are_closed_and_round_trip() {
        let cases = [
            ("chat", "total_tokens", "token"),
            ("responses", "total_tokens", "token"),
            ("messages", "total_tokens", "token"),
            ("generateContent", "total_tokens", "token"),
            ("embeddings", "total_tokens", "token"),
            ("interactions", "total_tokens", "token"),
            ("systemone", "total_tokens", "token"),
            ("live", "total_tokens", "token"),
            ("images", "images", "image"),
            ("cachedContents", "cache_storage", "token_second"),
            ("web_search", "search_success", "request"),
            ("alpha_search", "search_success", "request"),
            ("x_search", "search_success", "request"),
            ("proxy_search", "search_success", "request"),
            ("tts", "speech", "character"),
            ("stt", "audio", "millisecond"),
            ("realtime", "realtime_audio", "millisecond"),
            ("video", "video", "millisecond"),
        ];
        assert_eq!(cases.len(), CallOperation::NAMED.len());
        for (op, name, unit) in cases {
            let meter = spec(CallOperation::named(op).unwrap());
            assert_eq!((meter.name(), meter.unit().as_str()), (name, unit));
            assert_eq!(MeterSpec::named(name), Some(meter));
        }
        for (operation, name, unit) in [
            (VoiceSession, "realtime", "second"),
            (VideoTokens, "video_tokens", "token"),
            (VideoRead, "total_tokens", "token"),
            (Video480, "video_480p", "second"),
            (Video720, "video_720p", "second"),
            (Video1080, "video_1080p", "second"),
        ] {
            let meter = spec(operation);
            assert_eq!(MeterSpec::named(name), Some(meter));
            assert_eq!(meter.unit().as_str(), unit);
        }
        assert_eq!(CallOperation::named("unknown"), None);
        assert_eq!(CallOperation::video(360), None);
        assert_eq!(MeterSpec::named("tokens"), None);
        assert_eq!(spec(Generate).evidence(), "tokens");
    }
}
