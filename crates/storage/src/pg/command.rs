use super::{Error, Result, Tx, identity::delegation};
use application::write::{AuthenticatedWrite, Source, WriteMeta};
use core_types::UserId;
use sqlx::PgPool;

pub(super) const MODERATION: &str = "moderation";
pub(super) const ACCOUNT_POLICY: &str = "set_account_policy";
pub(super) const REDEEM_RESET: &str = "redeem_reset";
pub(super) const OPERATIONS: &str = "operations";

pub(super) struct Command {
    pub(super) actor: i64,
    pub(super) revision: i64,
    source: Source,
    action: &'static str,
    operation: String,
    pub(super) digest: Vec<u8>,
    target: Option<i64>,
}

impl Command {
    pub(super) fn authenticated(
        write: AuthenticatedWrite,
        action: &'static str,
        target: Option<i64>,
    ) -> Self {
        Self::new(write.meta, write.actor, write.revision, action, target)
    }

    pub(super) fn by(
        meta: WriteMeta,
        actor: &access::Actor,
        action: &'static str,
        target: Option<i64>,
    ) -> Self {
        Self::new(meta, actor.id, actor.revision, action, target)
    }

    pub(super) fn invocation(
        mut meta: WriteMeta,
        invocation: &gateway::chat::Invocation,
        action: &'static str,
        target: Option<i64>,
    ) -> Self {
        meta.source = Source::Invocation {
            grant: invocation.grant.get(),
            group: invocation.group.get(),
            dedicated: invocation.dedicated,
        };
        Self::new(
            meta,
            invocation.user.get(),
            invocation.revision,
            action,
            target,
        )
    }

    pub(super) fn new(
        meta: WriteMeta,
        actor: i64,
        revision: i64,
        action: &'static str,
        target: Option<i64>,
    ) -> Self {
        Self {
            actor,
            revision,
            source: meta.source,
            action,
            operation: meta.key,
            digest: meta.digest,
            target,
        }
    }

    async fn check(&self, tx: &mut Tx<'_>, admin: bool) -> Result<()> {
        match &self.source {
            Source::Invocation {
                grant,
                group,
                dedicated,
            } => {
                if admin {
                    return Err(Error::Forbidden);
                }
                sqlx::query("SELECT 1 FROM grants k JOIN users u ON u.id=k.user_id
                  JOIN memberships m ON m.user_id=u.id AND m.group_id=k.group_id
                  JOIN groups g ON g.id=k.group_id
                  WHERE k.id=$1 AND k.user_id=$2 AND k.group_id=$3 AND k.revision=$4
                  AND k.active AND NOT k.revoked AND (k.expires_at IS NULL OR k.expires_at>clock_timestamp())
                  AND u.enabled AND ($5 OR NOT g.antigravity_only) FOR SHARE")
                    .bind(grant).bind(self.actor).bind(group).bind(self.revision).bind(dedicated)
                    .fetch_optional(&mut **tx).await?.ok_or(Error::Stale)?;
                return Ok(());
            }
            Source::Delegated(binding) => delegation::guard(tx, self.actor, binding).await?,
            Source::Console => {}
        }
        sqlx::query(
            "SELECT 1 FROM users WHERE id=$1 AND enabled AND revision=$2
             AND (NOT $3 OR admin OR $4=ANY(scopes)) FOR SHARE",
        )
        .bind(self.actor)
        .bind(self.revision)
        .bind(admin)
        .bind(self.action)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::Stale)?;
        Ok(())
    }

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

#[derive(Clone)]
pub struct PgOperationResults {
    pub(super) ordinary: PgPool,
}

impl PgOperationResults {
    pub async fn replay_moderation(&self, write: &AuthenticatedWrite) -> Result<Option<i64>> {
        self.replay_admin(write, MODERATION).await
    }

    pub async fn replay_account_policy(&self, write: &AuthenticatedWrite) -> Result<Option<i64>> {
        self.replay_admin(write, ACCOUNT_POLICY).await
    }

    pub async fn replay_reset(&self, write: &AuthenticatedWrite) -> Result<Option<i64>> {
        self.replay_admin(write, REDEEM_RESET).await
    }

    pub async fn replay_test_report(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
    ) -> Result<Option<i64>> {
        self.replay(Command::by(meta, actor, OPERATIONS, None))
            .await
    }

    async fn replay_admin(
        &self,
        write: &AuthenticatedWrite,
        action: &'static str,
    ) -> Result<Option<i64>> {
        self.replay(Command::new(
            write.meta.clone(),
            write.actor,
            write.revision,
            action,
            None,
        ))
        .await
    }

    pub(super) async fn replay(&self, command: Command) -> Result<Option<i64>> {
        let mut tx = self.ordinary.begin().await?;
        command.check(&mut tx, true).await?;
        let result = command.result(&mut *tx).await?;
        tx.commit().await?;
        Ok(result)
    }
}

pub(super) async fn begin_admin(pool: &PgPool, command: Command) -> Result<Write<'static>> {
    start(pool, command, true).await
}

pub(super) async fn begin(pool: &PgPool, command: Command) -> Result<Write<'static>> {
    start(pool, command, false).await
}

async fn start(pool: &PgPool, command: Command, admin: bool) -> Result<Write<'static>> {
    let mut tx = pool.begin().await?;
    command.check(&mut tx, admin).await?;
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
    /// An upsert can resolve to an existing entity instead of the allocated id.
    pub(super) async fn set_result(&mut self, id: i64) -> Result<()> {
        if id != self.id {
            sqlx::query("UPDATE operations SET result_id=$4 WHERE principal_id=$1 AND operation=$2 AND operation_id=$3")
                .bind(self.command.actor)
                .bind(self.command.action)
                .bind(&self.command.operation)
                .bind(id)
                .execute(&mut *self.tx)
                .await?;
            self.id = id;
        }
        Ok(())
    }

    async fn audit(&mut self) -> Result<()> {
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
        Ok(())
    }

    /// Only a definite first commit conveys the right to dispatch externally.
    /// A lost reply is looked up using the same scoped operation and fingerprint.
    pub(super) async fn commit_intent(mut self, pool: &PgPool) -> Result<(i64, bool)> {
        self.audit().await?;
        if self.tx.commit().await.is_ok() {
            return Ok((self.id, self.fresh));
        }
        let id = self
            .command
            .result(pool)
            .await?
            .ok_or(Error::CommitUnknown)?;
        Ok((id, false))
    }

    pub(super) async fn commit(mut self) -> Result<i64> {
        self.audit().await?;
        self.tx.commit().await.map_err(|_| Error::CommitUnknown)?;
        Ok(self.id)
    }
}

impl application::write::OperationResults for PgOperationResults {
    async fn operation(
        &self,
        actor: UserId,
        operation: &str,
        identifier: &str,
    ) -> std::result::Result<i64, application::write::Failure> {
        Ok(sqlx::query_scalar("SELECT result_id FROM operations WHERE principal_id=$1 AND operation=$2 AND operation_id=$3")
            .bind(actor.get()).bind(operation).bind(identifier).fetch_one(&self.ordinary).await.map_err(Error::from)?)
    }
}
