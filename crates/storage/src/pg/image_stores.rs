use super::{Command, Error, Result, command};
use application::{
    image_stores::{Change, Profile, Profiles, Selection},
    write::{Failure, WriteMeta},
};
use sqlx::PgPool;

/// The list handler gets a projection, with no administrative write capability.
///
/// ```compile_fail,E0599
/// async fn retire(stores: &storage::PgImageStores, actor: &access::Actor, meta: application::write::WriteMeta) {
///     stores.retire_store(actor, meta, 1).await.unwrap();
/// }
/// ```
///
/// ```compile_fail,E0599
/// async fn adjust(stores: &storage::PgImageStores, op: application::write::WriteMeta, change: ledger::Adjustment) {
///     stores.adjust(op, change).await.unwrap();
/// }
/// ```
///
/// ```compile_fail,E0616
/// fn pool(stores: &storage::PgImageStores) -> &sqlx::PgPool {
///     &stores.ordinary
/// }
/// ```
#[derive(Clone)]
pub struct PgImageStores {
    pub(super) ordinary: PgPool,
}

impl Profiles for PgImageStores {
    async fn list(&self) -> std::result::Result<Vec<Profile>, Failure> {
        let rows = sqlx::query_as::<_, (i64, String, i32, bool, i64)>(
            "SELECT s.id, s.name, s.retention_hours, s.active,
                    (SELECT count(*) FROM image_jobs j
                     WHERE j.storage_profile = s.id AND j.state IN ('completed','sending','queued')) AS objects
             FROM image_stores s WHERE s.retired_at IS NULL ORDER BY s.id",
        )
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(|(id, name, retention_hours, active, objects)| Profile {
                id,
                name,
                retention_hours,
                active,
                objects,
            })
            .collect())
    }
}

impl PgImageStores {
    pub async fn probe(&self) -> std::result::Result<(), Failure> {
        Ok(self.probe_store().await?)
    }

    async fn probe_store(&self) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        sqlx::query("CREATE TEMP TABLE image_probe(data bytea) ON COMMIT DROP")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO image_probe SELECT convert_to(name,'UTF8') FROM image_stores WHERE active",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query("SELECT 1 FROM image_probe p JOIN image_stores s ON p.data=convert_to(s.name,'UTF8') WHERE s.active").fetch_one(&mut *tx).await?;
        tx.rollback().await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgImageStoreAdmin {
    pub(super) ordinary: PgPool,
}

impl Change for PgImageStoreAdmin {
    async fn activate_store(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
        selection: Selection,
    ) -> std::result::Result<(), Failure> {
        Ok(self.select_image_store(actor, meta, selection).await?)
    }

    async fn retire_store(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
        id: i64,
    ) -> std::result::Result<(), Failure> {
        Ok(self.retire_image_store(actor, meta, id).await?)
    }
}

impl PgImageStoreAdmin {
    async fn select_image_store(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
        selection: Selection,
    ) -> Result<()> {
        let cmd = Command::by(meta, actor, "image_store", selection.target());
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("LOCK TABLE image_stores IN SHARE ROW EXCLUSIVE MODE")
                .execute(&mut *w.tx)
                .await?;
            sqlx::query("UPDATE image_stores SET active=false WHERE active")
                .execute(&mut *w.tx)
                .await?;
            match selection {
                Selection::Activate(_) => {
                    sqlx::query("UPDATE image_stores SET active=true WHERE id=$1 AND retired_at IS NULL RETURNING id")
                    .bind(w.id)
                    .fetch_one(&mut *w.tx)
                    .await?;
                }
                Selection::Create {
                    name,
                    retention_hours,
                } => {
                    sqlx::query("INSERT INTO image_stores(id,name,retention_hours,active) VALUES($1,$2,$3,true)")
                    .bind(w.id).bind(name).bind(retention_hours).execute(&mut *w.tx).await?;
                }
            }
        }
        w.commit().await?;
        Ok(())
    }

    async fn retire_image_store(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
        store: i64,
    ) -> Result<()> {
        let cmd = Command::by(meta, actor, "retire_store", Some(store));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("LOCK TABLE image_stores IN SHARE ROW EXCLUSIVE MODE")
                .execute(&mut *w.tx)
                .await?;
            sqlx::query("UPDATE image_stores SET retired_at=clock_timestamp() WHERE id=$1 AND NOT active AND retired_at IS NULL
                AND NOT EXISTS(SELECT FROM image_jobs WHERE storage_profile=$1 AND state IN ('completed','queued','sending','review'))
                RETURNING id").bind(w.id).fetch_optional(&mut *w.tx).await?.ok_or(Error::Conflict)?;
        }
        w.commit().await?;
        Ok(())
    }
}
