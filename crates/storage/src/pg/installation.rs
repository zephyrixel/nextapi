use super::{Error, MIGRATIONS, PgPool, Result, identity::provision_user};
use application::installation::Installation;
use rand::{Rng, rngs::OsRng};

#[derive(Clone)]
pub struct PgInstallation {
    pub(super) ordinary: PgPool,
}

impl PgInstallation {
    pub async fn migrate(&self) -> Result<()> {
        MIGRATIONS
            .run(&self.ordinary)
            .await
            .map_err(|_| Error::Unavailable)
    }

    pub async fn initialize(&self, users: &[(String, String)]) -> Result<bool> {
        let mut tx = self.ordinary.begin().await?;
        sqlx::query("LOCK TABLE installation IN EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM installation)")
            .fetch_one(&mut *tx)
            .await?
        {
            return Ok(false);
        }
        if users.is_empty() {
            return Err(Error::Invalid);
        }
        for (index, (name, verifier)) in users.iter().enumerate() {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO users(name,verifier,admin) VALUES($1,$2,$3) RETURNING id",
            )
            .bind(name)
            .bind(verifier)
            .bind(index == 0)
            .fetch_one(&mut *tx)
            .await?;
            provision_user(&mut tx, id).await?;
            if index == 0 {
                sqlx::query("INSERT INTO installation(administrator,rail_material) VALUES($1,$2)")
                    .bind(id)
                    .bind(OsRng.r#gen::<[u8; 32]>().as_slice())
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("INSERT INTO audit(actor,action,subject) VALUES($1,'install',$1)")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Inspect only. A completely fresh database has no migration ledger.
    pub async fn preflight(&self) -> Result<Installation> {
        let empty: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (
            SELECT FROM pg_class WHERE relnamespace=current_schema()::regnamespace
              AND relkind IN ('r','p','v','m','S','f'))",
        )
        .fetch_one(&self.ordinary)
        .await?;
        if empty {
            return Ok(Installation::Empty);
        }
        // A rollback is safe only for an exact prefix of this binary's migrations.
        // Checking the last checksum alone misses gaps and earlier divergent changes.
        let applied: Vec<(i64, bool, Vec<u8>)> = sqlx::query_as(
            "SELECT version, success, checksum FROM _sqlx_migrations ORDER BY version",
        )
        .fetch_all(&self.ordinary)
        .await?;
        let mut expected = MIGRATIONS.iter();
        let compatible = applied.iter().all(|(version, success, checksum)| {
            *success
                && expected
                    .next()
                    .is_some_and(|m| m.version == *version && m.checksum.as_ref() == checksum)
        });
        let installed = compatible
            && expected.next().is_none()
            && sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM installation)")
                .fetch_one(&self.ordinary)
                .await?;
        Ok(if !compatible {
            Installation::Incompatible
        } else if installed {
            Installation::Ready
        } else {
            Installation::NeedsInit
        })
    }

    pub async fn rail_material(&self) -> Result<Vec<u8>> {
        Ok(sqlx::query_scalar("SELECT rail_material FROM installation")
            .fetch_one(&self.ordinary)
            .await?)
    }
}
