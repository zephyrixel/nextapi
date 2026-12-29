pub mod catalog;
pub mod identity;
pub mod jobs;
pub mod ledger;
pub mod orders;
pub mod runs;
mod slots;
pub mod work;

use sqlx::{PgPool, Postgres, Transaction};

pub struct StoreConfig {
    pub normal: u32,
    pub renewal: u32,
    pub settlement: u32,
    pub callback: u32,
    pub recovery: u32,
}

#[allow(dead_code)]
pub struct PgStore {
    ordinary: PgPool,
    renewal: PgPool,
    settlement: PgPool,
    callback: PgPool,
    recovery: PgPool,
}
type Tx<'a> = Transaction<'a, Postgres>;

pub enum StorageError {
    Unavailable,
    LockTimeout,
    Precondition,
    UniqueConflict,
    Serialization,
    CommitUnknown,
    InvalidValue,
}

impl PgStore {
    pub async fn connect(_endpoint: &str, _config: StoreConfig) -> Result<Self, StorageError> {
        todo!()
    }
}

pub static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!();

/// Only validated, already quantized amounts may be bound to numeric(28,8).
pub fn numeric(amount: &core_types::Amount) -> sqlx::types::BigDecimal {
    sqlx::types::BigDecimal::new(amount.atoms().into(), core_types::Amount::SCALE)
}
