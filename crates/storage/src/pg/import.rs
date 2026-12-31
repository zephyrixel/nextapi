use super::*;
use crate::migration::{Batch, BatchKind, Counts, ImportError, MigrationRun};

#[derive(Clone)]
pub struct PgImport {
    pub(super) ordinary: PgPool,
}

impl PgImport {
    pub async fn import_batch(
        &self,
        run: &MigrationRun,
        batch: Batch,
    ) -> std::result::Result<Counts, ImportError> {
        let kind = match batch.kind {
            BatchKind::Subjects => "subjects",
            BatchKind::Resources => "resources",
            BatchKind::Balances => "balances",
            BatchKind::Limits => "limits",
            BatchKind::Orders => "orders",
            BatchKind::Jobs => "jobs",
            BatchKind::Operations => "operations",
        };
        let number = |n| i64::try_from(n).map_err(|_| ImportError::InvalidBatch);
        let at = Time::from_timestamp_micros(run.snapshot_at.as_micros())
            .ok_or(ImportError::InvalidBatch)?;
        let mut tx = self
            .ordinary
            .begin()
            .await
            .map_err(|_| ImportError::Unavailable)?;
        let row: Option<(i64, i64, i64)> = sqlx::query_as(
            "SELECT b.imported,b.existing,b.exceptions FROM migration_runs r
             CROSS JOIN LATERAL shadow_import(r.id,$6,$7,$8,$9) b WHERE r.id=$1 AND r.partition=$2
               AND r.source_revision=$3 AND r.snapshot_at=$4 AND r.generation=$5",
        )
        .bind(number(run.id)?)
        .bind(&run.partition)
        .bind(&run.source_revision)
        .bind(at)
        .bind(number(run.generation)?)
        .bind(kind)
        .bind(number(batch.first)?)
        .bind(number(batch.last)?)
        .bind(number(batch.revision)?)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|err| {
            match err.as_database_error().and_then(|e| e.code()).as_deref() {
                Some("P1001") => ImportError::WrongWriter,
                Some("P1002") => ImportError::InvalidBatch,
                _ => ImportError::Unavailable,
            }
        })?;
        let (imported, existing, exceptions) = row.ok_or(ImportError::RevisionConflict)?;
        tx.commit().await.map_err(|_| ImportError::CommitUnknown)?;
        Ok(Counts {
            imported: imported as u64,
            existing: existing as u64,
            exceptions: exceptions as u64,
        })
    }
}
