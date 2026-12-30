use core_types::AttemptId;
use ledger::Meter;

/// Collected terminal evidence. Missing or contradictory usage is a review.
#[non_exhaustive]
pub struct Evidence {
    pub attempt: AttemptId,
    pub meter: Meter,
}
