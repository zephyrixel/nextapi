use chrono::{DateTime, Utc};

#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub enum TimeError {
    #[error("UTC timestamp is out of range")]
    OutOfRange,
    #[error("period must have a positive duration")]
    EmptyPeriod,
    #[error("period ends before its start")]
    ReversedPeriod,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InstantUtc(DateTime<Utc>);

impl InstantUtc {
    pub fn from_micros(value: i64) -> Result<Self, TimeError> {
        DateTime::from_timestamp_micros(value)
            .map(Self)
            .ok_or(TimeError::OutOfRange)
    }

    pub fn as_micros(self) -> i64 {
        self.0.timestamp_micros()
    }
}

/// Half-open interval in UTC microseconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Period {
    start: InstantUtc,
    end: InstantUtc,
}

impl Period {
    pub fn new(start: InstantUtc, end: InstantUtc) -> Result<Self, TimeError> {
        match start.cmp(&end) {
            std::cmp::Ordering::Less => Ok(Self { start, end }),
            std::cmp::Ordering::Equal => Err(TimeError::EmptyPeriod),
            std::cmp::Ordering::Greater => Err(TimeError::ReversedPeriod),
        }
    }

    pub fn start(self) -> InstantUtc {
        self.start
    }

    pub fn end(self) -> InstantUtc {
        self.end
    }

    pub fn contains(&self, at: InstantUtc) -> bool {
        (self.start..self.end).contains(&at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries_are_exact_and_half_open() {
        let [a, b, c] = [-1, 0, 1].map(|t| InstantUtc::from_micros(t).unwrap());
        assert_eq!(a.as_micros(), -1);
        assert!(!Period::new(a, b).unwrap().contains(b));
        assert!(Period::new(b, c).unwrap().contains(b));
        assert_eq!(Period::new(a, a), Err(TimeError::EmptyPeriod));
        assert_eq!(Period::new(c, a), Err(TimeError::ReversedPeriod));
        for t in [i64::MIN, i64::MAX] {
            assert_eq!(InstantUtc::from_micros(t), Err(TimeError::OutOfRange));
        }
    }
}
