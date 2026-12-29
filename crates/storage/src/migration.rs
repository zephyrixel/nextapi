use crate::PgStore;
use core_types::InstantUtc;

pub struct MigrationRun {
    pub id: u64,
    pub partition: String,
    pub source_revision: String,
    pub snapshot_at: InstantUtc,
    pub generation: u64,
}

pub enum BatchKind {
    Subjects,
    Resources,
    Balances,
    Limits,
    Orders,
    Jobs,
    Operations,
}

pub struct IdMap {
    pub kind: BatchKind,
    pub source: String,
    pub target: u64,
    pub revision: u64,
}

pub struct Exception {
    pub source: String,
    pub reason: String,
    pub owner: String,
    pub resolved_at: Option<InstantUtc>,
}

pub enum Writer {
    Legacy,
    Frozen,
    NextApi,
}

pub struct Handover {
    pub partition: String,
    pub writer: Writer,
    pub generation: u64,
    pub watermark: InstantUtc,
}

pub struct Batch {
    pub kind: BatchKind,
    pub first: u64,
    pub last: u64,
    pub revision: u64,
}

pub struct Counts {
    pub imported: u64,
    pub existing: u64,
    pub exceptions: u64,
}

pub enum ImportError {
    RevisionConflict,
    MappingConflict,
    WrongWriter,
    InvalidBatch,
    Unavailable,
    CommitUnknown,
}

impl PgStore {
    pub async fn import_batch(
        &self,
        _run: &MigrationRun,
        _batch: Batch,
    ) -> Result<Counts, ImportError> {
        todo!()
    }
}
