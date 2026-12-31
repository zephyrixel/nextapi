use super::{Error, PgStore, Result, Tx, mcp};
use sqlx::PgPool;

/// Caller-supplied idempotency key and fingerprint. The use case fixes the
/// action and the database allocates the result id.
pub struct Operation {
    pub key: String,
    pub digest: Vec<u8>,
}

impl Operation {
    pub(super) fn command(self, actor: core_types::UserId, action: &'static str) -> Command {
        Command {
            actor: actor.get(),
            action,
            operation: self.key,
            digest: self.digest,
            target: None,
        }
    }
}

/// A command and its result reference one commit. A competing insert waits
/// for the first writer before the separate fingerprint read.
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

pub(super) struct Write<'a> {
    pub(super) tx: Tx<'a>,
    pub(super) id: i64,
    pub(super) fresh: bool,
    pub(super) command: Command,
}

impl PgStore {
    /// Check a completed command without opening a transaction. The write path
    /// still arbitrates concurrent callers in `begin`.
    pub async fn replay(&self, command: &Command) -> Result<Option<i64>> {
        command.result(&self.ordinary).await
    }

    /// Hold the administrative revision until this command commits.
    pub(super) async fn begin_admin(
        &self,
        command: Command,
        revision: i64,
    ) -> Result<Write<'static>> {
        begin_admin(&self.ordinary, command, revision).await
    }

    pub(super) async fn begin(&self, command: Command) -> Result<Write<'static>> {
        begin(&self.ordinary, command).await
    }
}

pub(super) async fn begin_admin(
    pool: &PgPool,
    command: Command,
    revision: i64,
) -> Result<Write<'static>> {
    let mut write = begin(pool, command).await?;
    sqlx::query(
            "SELECT 1 FROM users WHERE id=$1 AND (admin OR $3=ANY(scopes)) AND enabled AND revision=$2 FOR SHARE",
        )
        .bind(write.command.actor)
        .bind(revision)
        .bind(write.command.action)
        .fetch_optional(&mut *write.tx)
        .await?
        .ok_or(Error::Stale)?;
    Ok(write)
}

pub(super) async fn begin(pool: &PgPool, mut command: Command) -> Result<Write<'static>> {
    let mut tx = pool.begin().await?;
    mcp::guard(&mut tx, &mut command).await?;
    let inserted: Option<i64> = sqlx::query_scalar(
            "INSERT INTO operations(principal_id,operation,operation_id,fingerprint,result_id)
             VALUES($1,$2,$3,$4,coalesce($5,nextval('entity_id'))) ON CONFLICT DO NOTHING RETURNING result_id",
        )
        .bind(command.actor)
        .bind(command.action)
        .bind(&command.operation)
        .bind(&command.digest)
        .bind(command.target)
        .fetch_optional(&mut *tx)
        .await?;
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

impl Write<'_> {
    pub(super) async fn commit(mut self) -> Result<i64> {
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
