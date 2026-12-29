use core_types::AttemptId;
use inference::{Acceptance, MeterObservation, Terminal};
use ledger::{Meter, ReviewReason};

/// Collected terminal evidence. Missing or contradictory usage is a review.
#[non_exhaustive]
pub struct Evidence {
    pub attempt: AttemptId,
    pub meter: Meter,
}

pub struct MeterCollector {
    pub attempt: AttemptId,
    pub capability: std::sync::Arc<inference::Capability>,
    pub observations: Vec<MeterObservation>,
}

impl MeterCollector {
    pub fn observe(&mut self, _observation: MeterObservation) -> Result<(), ReviewReason> {
        todo!()
    }

    pub fn finish(
        self,
        _terminal: Option<Terminal>,
        _acceptance: Acceptance,
    ) -> Result<Evidence, ReviewReason> {
        todo!()
    }
}
