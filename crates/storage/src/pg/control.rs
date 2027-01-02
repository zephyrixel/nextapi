use super::*;

use application::catalog::{Batches, Snapshot};
use application::site::{PublicSite, Settings};
use application::write::{Failure, WriteMeta};
use core_types::AccountId;
use pool::resources::Scheduling;
use sqlx::Row;

#[derive(Clone)]
pub struct PgControl {
    pub(super) ordinary: PgPool,
}

impl PgControl {
    pub async fn settings(&self, section: &str, actor: Option<&access::Actor>) -> Result<Settings> {
        sqlx::query(
            "SELECT revision,title,enabled FROM operator_settings WHERE section=$1
            AND (($2::bigint IS NULL AND section='site')
                OR section IN (SELECT visible_setting_sections($2,$3)))",
        )
        .bind(section)
        .bind(actor.map(|a| a.id))
        .bind(actor.map(|a| a.revision))
        .try_map(|row: sqlx::postgres::PgRow| {
            Ok(Settings {
                revision: row.try_get("revision")?,
                title: row.try_get("title")?,
                enabled: row.try_get("enabled")?,
            })
        })
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Forbidden)
    }

    async fn configure(&self, cmd: Command, section: &str, edit: Settings) -> Result<()> {
        let mut write = command::begin_admin(&self.ordinary, cmd).await?;
        let visible: bool =
            sqlx::query_scalar("SELECT $1 IN (SELECT visible_setting_sections($2,$3))")
                .bind(section)
                .bind(write.command.actor)
                .bind(write.command.revision)
                .fetch_one(&mut *write.tx)
                .await?;
        if !visible {
            // Distinguish a stale authority from a live grant for another section.
            write.command.check(&mut write.tx, true).await?;
            return Err(Error::Forbidden);
        }
        if write.fresh {
            let changed = sqlx::query(
                "WITH prior AS (
                    SELECT section,title,enabled FROM operator_settings
                    WHERE section=$1 AND revision=$2 FOR UPDATE
                ), changed AS (
                    UPDATE operator_settings s SET revision=revision+1,title=$3,enabled=$4
                    FROM prior p WHERE s.section=p.section
                    RETURNING s.section,s.revision,p.title previous_title,s.title,
                              p.enabled previous_enabled,s.enabled
                ) INSERT INTO setting_changes SELECT $5,* FROM changed",
            )
            .bind(section)
            .bind(edit.revision)
            .bind(edit.title)
            .bind(edit.enabled)
            .bind(write.id)
            .execute(&mut *write.tx)
            .await?;
            if changed.rows_affected() != 1 {
                return Err(Error::Stale);
            }
        }
        write.commit().await?;
        Ok(())
    }

    pub async fn public_site(&self) -> Result<PublicSite> {
        let site = self.settings("site", None).await?;
        Ok(PublicSite {
            title: site.title.ok_or(Error::Unavailable)?,
            revision: site.revision,
        })
    }
}

/// Keep each submitted account paired with its expected revision for SQL unnest.
pub(super) struct AccountSelection {
    pub(super) ids: Vec<i64>,
    pub(super) revisions: Vec<i64>,
}

impl FromIterator<(core_types::AccountId, i64)> for AccountSelection {
    fn from_iter<I: IntoIterator<Item = (core_types::AccountId, i64)>>(items: I) -> Self {
        let (ids, revisions) = items.into_iter().map(|(id, rev)| (id.get(), rev)).unzip();
        Self { ids, revisions }
    }
}

#[derive(Clone)]
pub struct PgAccountBatches {
    pub(super) ordinary: PgPool,
}

impl Batches for PgAccountBatches {
    async fn preview_schedule(
        &self,
        actor: &access::Actor,
        accounts: &[(AccountId, i64)],
        edit: Scheduling,
    ) -> std::result::Result<Snapshot, Failure> {
        if !edit.valid() {
            return Err(Failure::Invalid);
        }
        let (ids, revisions): (Vec<_>, Vec<_>) = accounts
            .iter()
            .map(|(id, revision)| (id.get(), *revision))
            .unzip();
        let snapshot = sqlx::query_as("INSERT INTO account_batches(actor,revision,ids,revisions,enabled,ceiling)
            SELECT $1,$2,array_agg(id ORDER BY id),array_agg(revision ORDER BY id),$5,$6 FROM accounts
            WHERE (id,revision) IN (SELECT * FROM unnest($3::bigint[],$4::bigint[]))
              AND ($7 OR parent_id IS NULL)
              AND EXISTS(SELECT FROM users WHERE id=$1 AND revision=$2 AND enabled FOR SHARE)
              AND batch_in_scope($1,$2,$3)
            HAVING count(*)=cardinality($3) AND count(*) BETWEEN 1 AND 100
            RETURNING id,expires_at,ids,revisions")
            .bind(actor.id).bind(actor.revision).bind(ids).bind(revisions)
            .bind(edit.enabled).bind(edit.ceiling).bind(edit.allows_shadow()).fetch_optional(&self.ordinary).await.map_err(Error::from)?;
        snapshot
            .map(|(id, expires_at, ids, revisions)| Snapshot {
                id,
                expires_at,
                ids,
                revisions,
            })
            .ok_or(Failure::Stale)
    }

    async fn schedule(
        &self,
        write: AuthenticatedWrite,
        id: i64,
        edit: Scheduling,
    ) -> std::result::Result<Snapshot, Failure> {
        let cmd = Command::authenticated(write, "batch", None);
        if !edit.valid() {
            return Err(Failure::Invalid);
        }
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        let (id, expires_at, ids, revisions) = sqlx::query_as("SELECT id,expires_at,ids,revisions FROM account_batches
            WHERE id=$1 AND actor=$2 AND revision=$3 AND enabled IS NOT DISTINCT FROM $4
              AND ceiling IS NOT DISTINCT FROM $5 AND (applied_by=$6 OR (applied_by IS NULL AND expires_at>clock_timestamp()))
            FOR UPDATE")
            .bind(id).bind(w.command.actor).bind(w.command.revision).bind(edit.enabled).bind(edit.ceiling).bind(w.id)
            .fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Stale)?;
        let batch = Snapshot {
            id,
            expires_at,
            ids,
            revisions,
        };
        if w.fresh {
            let tx = &mut *w.tx;
            // Same order as an individual edit. Validate the whole set before writing.
            let current: Vec<i64> = sqlx::query_scalar(
                "SELECT revision FROM accounts WHERE id=ANY($1) AND ($2 OR parent_id IS NULL)
                ORDER BY id FOR NO KEY UPDATE",
            )
            .bind(&batch.ids)
            .bind(edit.allows_shadow())
            .fetch_all(&mut *tx)
            .await
            .map_err(Error::from)?;
            // Association edits take the account lock too. Take a fresh
            // snapshot after waiting for them, before changing any group.
            let allowed: bool = sqlx::query_scalar("SELECT batch_in_scope($1,$2,$3)")
                .bind(w.command.actor)
                .bind(w.command.revision)
                .bind(&batch.ids)
                .fetch_one(&mut *tx)
                .await
                .map_err(Error::from)?;
            if current != batch.revisions || !allowed {
                return Err(Failure::Stale);
            }
            sqlx::query("WITH changed AS (
                SELECT id FROM groups WHERE id IN(SELECT group_id FROM account_groups WHERE account_id=ANY($1))
                ORDER BY id FOR NO KEY UPDATE)
                UPDATE groups g SET revision=g.revision+1 FROM changed c WHERE g.id=c.id")
                .bind(&batch.ids).execute(&mut *tx).await.map_err(Error::from)?;
            sqlx::query("UPDATE accounts SET enabled=coalesce($2,enabled),revision=revision+1 WHERE id=ANY($1)")
                .bind(&batch.ids).bind(edit.enabled).execute(&mut *tx).await.map_err(Error::from)?;
            if let Some(ceiling) = edit.ceiling {
                sqlx::query("WITH changed AS (
                    SELECT resource_id FROM capacity WHERE kind='account' AND resource_id=ANY($1)
                    ORDER BY resource_id FOR UPDATE)
                    UPDATE capacity c SET ceiling=$2 FROM changed WHERE c.kind='account' AND c.resource_id=changed.resource_id")
                    .bind(&batch.ids).bind(ceiling).execute(&mut *tx).await.map_err(Error::from)?;
            }
            sqlx::query("UPDATE account_batches SET applied_by=$1 WHERE id=$2 AND expires_at>clock_timestamp() RETURNING id")
                .bind(w.id).bind(id).fetch_optional(&mut *tx).await.map_err(Error::from)?.ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(batch)
    }
}

impl application::site::SettingsStore for PgControl {
    async fn read_settings(
        &self,
        section: &str,
        actor: &access::Actor,
    ) -> std::result::Result<Settings, Failure> {
        Ok(self.settings(section, Some(actor)).await?)
    }

    async fn configure(
        &self,
        actor: &access::Actor,
        write: WriteMeta,
        section: &str,
        settings: Settings,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::by(write, actor, "settings", None);
        Ok(PgControl::configure(self, cmd, section, settings).await?)
    }
}
