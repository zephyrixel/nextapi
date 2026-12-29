use super::PgStore;
use access::{AuditIntent, Grant};
use pool::{CatalogError, CatalogScope, CatalogStore, Revision, RevisionPlan, Snapshot};

pub struct Publish {
    pub grant: Grant,
    pub plan: RevisionPlan,
    pub audit: AuditIntent,
}

pub enum WriteError {
    Conflict,
    Invalid,
    Denied,
    Unavailable,
    CommitUnknown,
}

impl PgStore {
    pub async fn publish(&self, _cmd: Publish) -> Result<Revision, WriteError> {
        todo!()
    }
}

impl CatalogStore for PgStore {
    async fn snapshot(
        &self,
        _scope: CatalogScope,
        _revision: Option<Revision>,
    ) -> Result<Snapshot, CatalogError> {
        todo!()
    }
}
