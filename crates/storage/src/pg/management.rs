use super::*;
use application::{catalog::Management, write::Failure};

#[derive(Clone)]
pub struct PgManagement {
    pub(super) ordinary: PgPool,
}

impl Management for PgManagement {
    async fn edit_group(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        expected: i64,
        name: Option<String>,
        sort: Option<i32>,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "edit_group", Some(group));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE groups SET name=coalesce($3,name),sort_order=coalesce($4,sort_order),revision=revision+1
            WHERE id=$1 AND revision=$2 RETURNING id")
          .bind(w.id).bind(expected).bind(name).bind(sort).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(())
    }

    async fn delete_group(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        expected: i64,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "delete_group", Some(group));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT 1 FROM groups WHERE id=$1 AND revision=$2 FOR UPDATE")
                .bind(w.id)
                .bind(expected)
                .fetch_optional(&mut *w.tx)
                .await
                .map_err(Error::from)?
                .ok_or(Error::Stale)?;
            // Foreign keys reject groups with dependencies. Never cascade historical grants or prices.
            for stmt in [
                "DELETE FROM routes WHERE group_id=$1",
                "DELETE FROM channels WHERE group_id=$1",
                "DELETE FROM memberships WHERE group_id=$1",
                "DELETE FROM groups WHERE id=$1",
            ] {
                sqlx::query(stmt)
                    .bind(w.id)
                    .execute(&mut *w.tx)
                    .await
                    .map_err(Error::from)?;
            }
        }
        w.commit().await?;
        Ok(())
    }

    async fn clear_transient(
        &self,
        write: AuthenticatedWrite,
        account: i64,
        expected: i64,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "clear_account_error", Some(account));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE accounts SET revision=revision+1 WHERE id=$1 AND revision=$2 RETURNING id",
            )
            .bind(w.id)
            .bind(expected)
            .fetch_optional(&mut *w.tx)
            .await
            .map_err(Error::from)?
            .ok_or(Error::Stale)?;
            sqlx::query("DELETE FROM model_pauses WHERE account_id=$1 AND reason='unavailable'")
                .bind(w.id)
                .execute(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            // The health worker must still establish identity. Never fabricate a successful check.
            sqlx::query(
                "UPDATE account_authorizations SET next_check=now()
            WHERE account_id=$1 AND health<>'healthy' AND leased_until IS NULL",
            )
            .bind(w.id)
            .execute(&mut *w.tx)
            .await
            .map_err(Error::from)?;
        }
        w.commit().await?;
        Ok(())
    }
}
