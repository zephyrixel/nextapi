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

#[cfg(test)]
mod tests {
    use super::*;
    use inference::media::ResponseUsage;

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
