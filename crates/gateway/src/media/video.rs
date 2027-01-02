use crate::chat::Usage;
use ledger::{Dimension, MeterSpec};

pub fn resolution(meter: MeterSpec) -> Option<String> {
    match meter.dimension() {
        Dimension::Video { height } => Some(format!("{height}p")),
        _ => None,
    }
}

pub fn response_usage(measured: inference::media::ResponseUsage) -> Option<Usage> {
    (measured.input.checked_add(measured.output) == Some(measured.total)
        && measured
            .cached
            .is_none_or(|cached| cached <= measured.input))
    .then_some(Usage {
        total: measured.total,
        input: Some(measured.input),
        cached_input: measured.cached,
        cache_written: None,
        tier: None,
    })
}

pub fn output_units(
    meter: MeterSpec,
    elapsed: inference::MediaMeasurement,
    reported_resolution: Option<&str>,
    tokens: Option<u32>,
) -> Option<u32> {
    if meter == MeterSpec::VIDEO_TOKENS {
        return tokens.filter(|&tokens| tokens > 0);
    }
    if reported_resolution.is_some_and(|value| Some(value) != resolution(meter).as_deref()) {
        return None;
    }
    crate::meter::media_units(meter, elapsed)
}

use super::admission::MediaOperation;
use crate::meter::{CallOperation, spec};
use inference::{
    MediaMeasurement,
    media::{VideoInput, VideoProtocol},
};

pub fn valid_prompt(prompt: &str) -> bool {
    !prompt.trim().is_empty() && prompt.len() <= 8192
}

pub fn acceptable_upload(size: usize, fact: Option<MediaMeasurement>) -> bool {
    size <= inference::media::VIDEO_LIMIT
        && matches!(fact,Some(MediaMeasurement::Elapsed{ticks,ticks_per_second}) if ticks<=120*ticks_per_second)
}

pub struct Options {
    pub prompt: Option<String>,
    pub content: Option<Vec<String>>,
    pub duration: Option<u32>,
    pub resolution: Option<String>,
    pub aspect_ratio: Option<String>,
    pub ratio: Option<String>,
    pub generate_audio: Option<bool>,
    pub watermark: Option<bool>,
    pub file: Option<i64>,
}

pub struct Plan {
    pub operation: MediaOperation,
    pub prompt: String,
    pub input: VideoInput,
    pub height: u16,
    pub duration: u32,
    pub meter: MeterSpec,
    pub bound: Option<u32>,
    pub file: Option<i64>,
    requested_duration: Option<u32>,
}

impl Options {
    pub fn plan(self, operation: MediaOperation) -> Option<Plan> {
        let duration = self.duration.unwrap_or(5);
        let height = match self.resolution.as_deref().unwrap_or("720p") {
            "480p" => 480,
            "720p" => 720,
            "1080p" if matches!(operation, MediaOperation::Seedance) => 1080,
            _ => return None,
        };
        if !(1..=15).contains(&duration)
            || self
                .ratio
                .iter()
                .chain(&self.aspect_ratio)
                .any(|s| !matches!(s.as_str(), "16:9" | "9:16" | "1:1" | "4:3" | "3:4" | "21:9"))
        {
            return None;
        }
        let (prompt, input, meter, bound) = match operation {
            MediaOperation::Seedance => {
                if self.prompt.is_some() || self.file.is_some() || self.aspect_ratio.is_some() {
                    return None;
                }
                let [text]: [String; 1] = self.content?.try_into().ok()?;
                (
                    text,
                    VideoInput::Seedance {
                        ratio: self.ratio.unwrap_or_else(|| "16:9".into()),
                        generate_audio: self.generate_audio.unwrap_or(false),
                        watermark: self.watermark.unwrap_or(true),
                    },
                    spec(CallOperation::VideoTokens),
                    None,
                )
            }
            MediaOperation::Video | MediaOperation::VideoEdit | MediaOperation::VideoExtension => {
                if self.file.is_some()
                    != matches!(
                        operation,
                        MediaOperation::VideoEdit | MediaOperation::VideoExtension
                    )
                    || self.content.is_some()
                    || self.ratio.is_some()
                    || self.generate_audio.is_some()
                    || self.watermark.is_some()
                {
                    return None;
                }
                (
                    self.prompt?,
                    VideoInput::Standard {
                        aspect_ratio: self.aspect_ratio,
                        edit: matches!(operation, MediaOperation::VideoEdit),
                    },
                    spec(CallOperation::video(height)?),
                    Some(duration),
                )
            }
            _ => return None,
        };
        valid_prompt(&prompt).then_some(Plan {
            operation,
            prompt,
            input,
            height,
            duration,
            meter,
            bound,
            file: self.file,
            requested_duration: self.duration,
        })
    }
}

impl Plan {
    pub fn grok(prompt: String, duration: u32) -> Option<Self> {
        if !valid_prompt(&prompt) || !(1..=15).contains(&duration) {
            return None;
        }
        let meter = spec(CallOperation::VideoDuration);
        Some(Self {
            operation: MediaOperation::GrokVideo,
            prompt,
            input: VideoInput::Grok,
            height: 0,
            duration,
            meter,
            bound: Some(meter.duration(u64::from(duration), 1)?),
            file: None,
            requested_duration: Some(duration),
        })
    }
    pub fn measure(&mut self, measure: impl FnOnce() -> Option<MediaMeasurement>) -> Option<()> {
        if matches!(self.operation, MediaOperation::VideoEdit) {
            let duration = crate::meter::media_units(self.meter, measure()?)?;
            if duration > 15 || self.requested_duration.is_some_and(|n| n != duration) {
                return None;
            }
            self.duration = duration;
            self.bound = Some(duration);
        }
        Some(())
    }
}

pub struct Status {
    pub state: String,
    pub operation: String,
    pub model: String,
    pub units: Option<i64>,
    pub meter: MeterSpec,
}

// Standard and Grok jobs share the historical "generations" operation.
// Only Grok records duration in milliseconds.
pub fn protocol(operation: &str, meter: MeterSpec) -> VideoProtocol {
    if operation == MediaOperation::Seedance.name() {
        VideoProtocol::Seedance
    } else if meter == MeterSpec::VIDEO {
        VideoProtocol::Grok
    } else {
        VideoProtocol::Standard
    }
}

pub fn poll_capability(protocol: VideoProtocol) -> &'static str {
    match protocol {
        VideoProtocol::Seedance => MediaOperation::Seedance,
        VideoProtocol::Grok => MediaOperation::GrokVideo,
        VideoProtocol::Standard => MediaOperation::Video,
    }
    .capability()
}

#[derive(Debug, Eq, PartialEq)]
pub enum Delivery {
    Content,
    Wait,
    Accepted,
    Failed,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Cancel {
    Missing,
    Released,
    Request,
}

impl Status {
    pub fn belongs_to(&self, operation: &str) -> bool {
        super::admission::capability(&self.operation) == operation
    }

    pub fn ready(&self) -> bool {
        self.state == "settled"
    }

    pub fn protocol(&self) -> VideoProtocol {
        protocol(&self.operation, self.meter)
    }

    pub fn delivery(&self, wait: bool) -> Delivery {
        if self.protocol() != VideoProtocol::Grok {
            return Delivery::Accepted;
        }
        match self.state.as_str() {
            "settled" => Delivery::Content,
            "running" if wait => Delivery::Wait,
            "running" => Delivery::Accepted,
            _ => Delivery::Failed,
        }
    }

    pub fn cancellation(&self) -> Cancel {
        if self.protocol() != VideoProtocol::Seedance {
            Cancel::Missing
        } else if self.state == "released" {
            Cancel::Released
        } else {
            Cancel::Request
        }
    }
}

pub fn allowed_tokens(tokens: Option<u32>, ceiling: i32) -> bool {
    tokens.is_none_or(|n| n > 0 && i64::from(n) <= i64::from(ceiling))
}

#[cfg(test)]
mod tests {
    use super::*;
    use inference::media::ResponseUsage;

    #[test]
    fn persisted_video_jobs_keep_protocol_delivery_and_cancellation() {
        let mut job = Status {
            state: "running".into(),
            operation: "generations".into(),
            model: "example-video".into(),
            units: None,
            meter: MeterSpec::VIDEO_720,
        };
        assert_eq!(job.protocol(), VideoProtocol::Standard);
        assert_eq!(poll_capability(job.protocol()), "videos");
        assert_eq!(job.delivery(true), Delivery::Accepted);
        job.meter = MeterSpec::VIDEO;
        assert_eq!(job.protocol(), VideoProtocol::Grok);
        assert_eq!(poll_capability(job.protocol()), "video");
        assert!(job.belongs_to("videos"));
        assert_eq!(job.delivery(true), Delivery::Wait);
        assert_eq!(job.delivery(false), Delivery::Accepted);
        job.state = "settled".into();
        assert_eq!(job.delivery(true), Delivery::Content);
        assert_eq!(job.cancellation(), Cancel::Missing);
        job.operation = "seedance".into();
        job.meter = MeterSpec::VIDEO_TOKENS;
        assert_eq!(job.protocol(), VideoProtocol::Seedance);
        assert_eq!(poll_capability(job.protocol()), "seedance");
        assert!(!job.belongs_to("videos"));
        assert_eq!(job.cancellation(), Cancel::Request);
        job.state = "released".into();
        assert_eq!(job.cancellation(), Cancel::Released);
    }

    #[test]
    fn video_response_requires_consistent_token_evidence() {
        let receipt = |total, cached| ResponseUsage {
            input: 6,
            output: 4,
            total,
            cached,
        };
        let usage = response_usage(receipt(10, Some(6))).unwrap();
        assert_eq!(usage.total, 10);
        assert!(response_usage(receipt(11, Some(6))).is_none());
        assert!(response_usage(receipt(10, Some(7))).is_none());
    }
}
