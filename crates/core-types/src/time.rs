pub enum TimeError {
    OutOfRange,
    EmptyPeriod,
    ReversedPeriod,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InstantUtc(i64);

impl InstantUtc {
    pub fn from_micros(_value: i64) -> Result<Self, TimeError> {
        todo!()
    }

    pub fn as_micros(self) -> i64 {
        todo!()
    }
}

/// Half-open interval in UTC microseconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Period {
    start: InstantUtc,
    end: InstantUtc,
}

impl Period {
    pub fn new(_start: InstantUtc, _end: InstantUtc) -> Result<Self, TimeError> {
        todo!()
    }

    pub fn start(self) -> InstantUtc {
        todo!()
    }

    pub fn end(self) -> InstantUtc {
        todo!()
    }

    pub fn contains(&self, _at: InstantUtc) -> bool {
        todo!()
    }
}
