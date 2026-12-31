pub mod accounts;
pub mod affiliates;
pub mod audit;
pub mod batch;
pub mod catalog;
pub mod community;
pub mod control;
pub mod dispatch;
pub mod entitlements;
pub mod factors;
mod finish;
pub mod governance;
pub mod grok;
pub mod identity;
mod import;
pub mod jobs;
pub mod ledger;
mod management;
pub mod mcp;
pub mod media;
pub mod members;
pub mod metrics;
pub mod moderation;
pub mod monitor;
pub mod oauth;
pub mod operations;
pub mod orders;
pub mod overview;
pub mod payments;
pub mod presence;
pub mod production;
pub mod profiles;
pub mod promotions;
pub mod provider_objects;
pub mod proxies;
pub mod rebuild;
mod recovery;
mod refunds;
pub mod resets;
pub mod routing;
pub mod runs;
pub mod search;
pub mod signals;
mod slots;
pub mod tariffs;
pub mod telemetry;
pub mod usage;
pub mod voices;
pub mod work;

use StorageError as Error;
use sqlx::{Connection, PgPool, Postgres, Transaction, postgres::PgPoolOptions};
use std::time::Duration;

pub struct PgStore {
    ordinary: PgPool,
    renewal: PgPool,
    settlement: PgPool,
    callback: PgPool,
    recovery: PgPool,
}
type Tx<'a> = Transaction<'a, Postgres>;
type Result<T> = std::result::Result<T, Error>;
type Time = chrono::DateTime<chrono::Utc>;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database unavailable")]
    Unavailable,
    #[error("invalid input")]
    Invalid,
    #[error("not authenticated")]
    Authentication,
    #[error("insufficient scope")]
    Forbidden,
    #[error("resource not found")]
    Missing,
    #[error("revision changed")]
    Stale,
    #[error("conflicting operation")]
    Conflict,
    #[error("not eligible")]
    Denied,
    #[error("rate exceeded")]
    Rate,
    #[error("commit not confirmed")]
    CommitUnknown,
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::PoolTimedOut => {
                eprintln!("database pool timeout");
                Self::Unavailable
            }
            sqlx::Error::RowNotFound => Self::Missing,
            sqlx::Error::Database(e) if e.is_unique_violation() => Self::Conflict,
            sqlx::Error::Database(e) if e.is_foreign_key_violation() || e.is_check_violation() => {
                Self::Invalid
            }
            sqlx::Error::Database(e) => {
                // Never include SQL parameters, server detail or connection strings.
                eprintln!("database error code {:?}", e.code());
                Self::Unavailable
            }
            _ => Self::Unavailable,
        }
    }
}

pub static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!();

pub fn numeric(amount: &core_types::Amount) -> sqlx::types::BigDecimal {
    sqlx::types::BigDecimal::new(amount.atoms().into(), core_types::Amount::SCALE)
}

impl PgStore {
    pub async fn connect(endpoint: &str) -> Result<Self> {
        let pool = |limit| {
            PgPoolOptions::new()
                .max_connections(limit)
                // SQLx checks the connection on return. Avoid a second
                // round trip on immediate reuse, but probe idle sockets.
                .test_before_acquire(false)
                .before_acquire(|conn, meta| {
                    Box::pin(async move {
                        if meta.idle_for >= Duration::from_secs(1) {
                            conn.ping().await?;
                        }
                        Ok(true)
                    })
                })
                .acquire_timeout(Duration::from_secs(8))
                .connect_lazy(endpoint)
        };
        let store = Self {
            ordinary: pool(24)?,
            renewal: pool(4)?,
            settlement: pool(8)?,
            callback: pool(2)?,
            recovery: pool(2)?,
        };
        store.ping().await?;
        Ok(store)
    }
    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.ordinary).await?;
        Ok(())
    }
}

// A command and its result reference commit together. A competing insert waits
// for the first writer before the separate fingerprint read.
pub struct Command {
    pub actor: i64,
    pub action: &'static str,
    pub operation: String,
    pub digest: Vec<u8>,
    pub target: Option<i64>,
}

impl Command {
    async fn result<'a>(&self, db: impl sqlx::PgExecutor<'a>) -> Result<Option<i64>> {
        let row: Option<(i64, bool)> = sqlx::query_as(
            "SELECT result_id,fingerprint=$4 FROM operations
             WHERE principal_id=$1 AND operation=$2 AND operation_id=$3",
        )
        .bind(self.actor)
        .bind(self.action)
        .bind(&self.operation)
        .bind(&self.digest)
        .fetch_optional(db)
        .await?;
        match row {
            Some((_, false)) => Err(Error::Conflict),
            Some((id, true)) => Ok(Some(id)),
            None => Ok(None),
        }
    }
}

struct Write<'a> {
    tx: Tx<'a>,
    id: i64,
    fresh: bool,
    command: Command,
}

impl PgStore {
    // Skip external preflight on a committed retry. begin still arbitrates
    // concurrent writers after preflight, without holding locks over the network.
    pub async fn replay(&self, command: &Command) -> Result<Option<i64>> {
        command.result(&self.ordinary).await
    }

    // A session snapshot can become stale while an operation waits on
    // another writer. Hold the admin revision until this command commits.
    async fn begin_admin(&self, command: Command, revision: i64) -> Result<Write<'static>> {
        let mut write = self.begin(command).await?;
        sqlx::query(
            "SELECT 1 FROM users WHERE id=$1 AND (admin OR $3=ANY(scopes)) AND enabled AND revision=$2 FOR SHARE",
        )
        .bind(write.command.actor)
        .bind(revision).bind(write.command.action)
        .fetch_optional(&mut *write.tx)
        .await?
        .ok_or(Error::Stale)?;
        Ok(write)
    }

    async fn begin(&self, mut command: Command) -> Result<Write<'static>> {
        let mut tx = self.ordinary.begin().await?;
        mcp::guard(&mut tx, &mut command).await?;
        let inserted:Option<i64>=sqlx::query_scalar("INSERT INTO operations(principal_id,operation,operation_id,fingerprint,result_id)
            VALUES($1,$2,$3,$4,coalesce($5,nextval('entity_id'))) ON CONFLICT DO NOTHING RETURNING result_id")
            .bind(command.actor).bind(command.action).bind(&command.operation).bind(&command.digest).bind(command.target)
            .fetch_optional(&mut *tx).await?;
        let id = match inserted {
            Some(id) => id,
            None => command.result(&mut *tx).await?.ok_or(Error::Conflict)?,
        };
        Ok(Write {
            tx,
            id,
            fresh: inserted.is_some(),
            command,
        })
    }
}

impl Write<'_> {
    async fn commit(mut self) -> Result<i64> {
        if self.fresh {
            sqlx::query(
                "WITH a AS (INSERT INTO audit(actor,action,subject) VALUES($1,$2,$3) RETURNING id)
                INSERT INTO outbox(source,kind) SELECT id,'changed' FROM a",
            )
            .bind(self.command.actor)
            .bind(self.command.action)
            .bind(self.id)
            .execute(&mut *self.tx)
            .await?;
        }
        self.tx.commit().await.map_err(|_| Error::CommitUnknown)?;
        Ok(self.id)
    }
}
