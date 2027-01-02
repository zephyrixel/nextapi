use ledger::MeterSpec;
use std::time::Duration;

pub fn limit(requested: Option<u32>) -> Option<u32> {
    let seconds = requested.unwrap_or(300);
    (1..=1800).contains(&seconds).then_some(seconds)
}

pub fn usage(meter: MeterSpec, elapsed: Duration, seconds: u32) -> Option<u32> {
    let nanos = elapsed.min(Duration::from_secs(seconds.into())).as_nanos();
    Some(
        meter
            .duration(u64::try_from(nanos).ok()?, 1_000_000_000)?
            .max(1),
    )
}

pub enum Session {
    Stream,
    Metered(u32),
}
pub fn session(stream: bool, seconds: Option<u32>) -> Option<Session> {
    if stream {
        seconds.is_none().then_some(Session::Stream)
    } else {
        limit(seconds).map(Session::Metered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_bound_and_metered_duration() {
        assert_eq!(limit(None), Some(300));
        assert_eq!(limit(Some(1801)), None);
        let meter = crate::meter::spec(crate::meter::CallOperation::VoiceSession);
        assert_eq!(usage(meter, Duration::ZERO, 300), Some(1));
        assert_eq!(usage(meter, Duration::from_millis(1001), 300), Some(2));
        assert_eq!(usage(meter, Duration::from_secs(301), 300), Some(300));
    }
}
