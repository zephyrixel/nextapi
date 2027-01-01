use super::*;
use ::ledger::reconciliation::{BalanceCheck, WindowCheck};
use application::{notifications::Notice, write::Failure};
use core_types::UserId;
use sqlx::Row;

impl application::notifications::Notices for PgUserSignals {
    async fn notices(&self, owner: UserId) -> std::result::Result<Vec<Notice>, Failure> {
        Ok(sqlx::query(
            "SELECT id,call_id,kind,created_at FROM notices
            WHERE owner_id=$1 ORDER BY id DESC LIMIT 100",
        )
        .bind(owner.get())
        .try_map(|row| {
            Ok(Notice {
                id: row.try_get("id")?,
                call_id: row.try_get("call_id")?,
                kind: row.try_get("kind")?,
                created_at: row.try_get("created_at")?,
            })
        })
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?)
    }
}

impl application::finance::Reconciliation for PgReconciliation {
    async fn reconcile(
        &self,
        actor: &access::Actor,
    ) -> std::result::Result<Vec<BalanceCheck>, Failure> {
        Ok(sqlx::query(
            "SELECT owner_id,booked::text,held::text,expected_booked::text,expected_held::text,
            (booked=expected_booked AND held=expected_held) matched FROM wallet_reconciliation
            CROSS JOIN reconciliation_scope($1,$2) s
            WHERE s.site_wide OR owner_id=ANY(s.owners)
            ORDER BY matched,owner_id",
        )
        .bind(actor.id)
        .bind(actor.revision)
        .try_map(|row| {
            Ok(BalanceCheck {
                owner_id: row.try_get("owner_id")?,
                booked: row.try_get("booked")?,
                held: row.try_get("held")?,
                expected_booked: row.try_get("expected_booked")?,
                expected_held: row.try_get("expected_held")?,
                matched: row.try_get("matched")?,
            })
        })
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?)
    }

    async fn window_checks(
        &self,
        actor: &access::Actor,
    ) -> std::result::Result<Vec<WindowCheck>, Failure> {
        Ok(sqlx::query("SELECT w.id,w.scope_kind,w.dimension,w.used::text,w.held::text,
            r.expected_used::text,r.expected_held::text,(w.used=r.expected_used AND w.held=r.expected_held) matched
            FROM quota_reconciliation r JOIN quota_windows w USING(id)
            CROSS JOIN reconciliation_scope($1,$2) a
            LEFT JOIN grants g ON w.scope_kind='invocation' AND g.id=w.scope_id
            LEFT JOIN subscriptions s ON w.scope_kind='subscription' AND s.id=w.scope_id
            WHERE a.site_wide OR coalesce(g.user_id,s.user_id)=ANY(a.owners)
            ORDER BY matched,w.id").bind(actor.id).bind(actor.revision).try_map(|row| Ok(WindowCheck { id: row.try_get("id")?, scope_kind: row.try_get("scope_kind")?, dimension: row.try_get("dimension")?, used: row.try_get("used")?, held: row.try_get("held")?, expected_used: row.try_get("expected_used")?, expected_held: row.try_get("expected_held")?, matched: row.try_get("matched")? })).fetch_all(&self.ordinary).await.map_err(Error::from)?)
    }
}

#[derive(Clone)]
pub struct PgRebuild {
    pub(super) ordinary: PgPool,
}

impl application::finance::Repair for PgRebuild {
    /// A projection update never emits a new money entry. Take the source
    /// mutex before reading the view so that a concurrent C cannot be lost.
    async fn rebuild(
        &self,
        write: AuthenticatedWrite,
        user: i64,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "rebuild", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT owner_id FROM wallets WHERE owner_id=$1 FOR UPDATE")
                .bind(user)
                .fetch_one(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            sqlx::query(
                "WITH repaired AS (INSERT INTO projection_repairs
                SELECT $1,owner_id,booked,held,expected_booked,expected_held
                FROM wallet_reconciliation WHERE owner_id=$2 RETURNING new_booked,new_held)
                UPDATE wallets SET booked=new_booked,held=new_held FROM repaired WHERE owner_id=$2",
            )
            .bind(w.id)
            .bind(user)
            .execute(&mut *w.tx)
            .await
            .map_err(Error::from)?;
        }
        Ok(w.commit().await?)
    }

    async fn rebuild_window(
        &self,
        write: AuthenticatedWrite,
        window: i64,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "rebuild_window", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT id FROM quota_windows WHERE id=$1 FOR UPDATE")
                .bind(window)
                .fetch_one(&mut *w.tx)
                .await
                .map_err(Error::from)?;
            sqlx::query(
                "WITH repaired AS (INSERT INTO window_repairs
                    SELECT $1,id,used,held,expected_used,expected_held
                    FROM quota_reconciliation WHERE id=$2 RETURNING new_used,new_held)
                UPDATE quota_windows SET used=new_used,held=new_held FROM repaired WHERE id=$2",
            )
            .bind(w.id)
            .bind(window)
            .execute(&mut *w.tx)
            .await
            .map_err(Error::from)?;
        }
        Ok(w.commit().await?)
    }
}

impl application::finance::Archive for PgRebuild {
    async fn archive(
        &self,
        write: AuthenticatedWrite,
        until: Time,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "archive", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE operations SET archived_at=clock_timestamp()
                WHERE archived_at IS NULL AND completed_at<$1 AND completed_at<now()",
            )
            .bind(until)
            .execute(&mut *w.tx)
            .await
            .map_err(Error::from)?;
        }
        Ok(w.commit().await?)
    }
}
