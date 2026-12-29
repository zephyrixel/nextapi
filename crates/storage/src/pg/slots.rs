//! Lock acquisition and the subsequent fresh occupancy snapshot are separate statements.
#![allow(dead_code)]
use super::{StorageError, Tx};
use core_types::{CapacityId, InstantUtc};
use gateway::LeaseSet;
pub(super) enum LockMode {
    Allocate,
    Renew,
    Resize,
}
pub(super) struct Occupancy {
    pub capacity: CapacityId,
    pub used: u32,
    pub limit: u32,
    pub checked_at: InstantUtc,
}
pub(super) async fn lock(
    _tx: &mut Tx<'_>,
    _resources: &[CapacityId],
    _mode: LockMode,
) -> Result<(), StorageError> {
    todo!()
}
pub(super) async fn snapshot(
    _tx: &mut Tx<'_>,
    _resources: &[CapacityId],
) -> Result<Vec<Occupancy>, StorageError> {
    todo!()
}
pub(super) async fn release(_tx: &mut Tx<'_>, _owned: &LeaseSet) -> Result<(), StorageError> {
    todo!()
}
