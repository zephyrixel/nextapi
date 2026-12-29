use super::{PgStore, StorageError, Tx};
use ::ledger::{Adjustment, LedgerError, LedgerStore, PostingPlan, PostingReceipt};

#[allow(dead_code)]
pub(super) async fn apply(
    _tx: &mut Tx<'_>,
    _plan: PostingPlan,
) -> Result<PostingReceipt, StorageError> {
    todo!()
}

impl LedgerStore for PgStore {
    async fn adjust(&self, _cmd: Adjustment) -> Result<PostingReceipt, LedgerError> {
        todo!()
    }
}
