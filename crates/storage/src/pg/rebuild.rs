use super::*;
use core_types::UserId;

#[derive(sqlx::FromRow)]
pub struct WindowCheck {
    pub id: i64,
    pub scope_kind: String,
    pub dimension: String,
    pub used: String,
    pub held: String,
    pub expected_used: String,
    pub expected_held: String,
    pub matched: bool,
}

#[derive(sqlx::FromRow)]
pub struct Notice {
    pub id: i64,
    pub call_id: i64,
    pub kind: String,
    pub created_at: Time,
}

impl PgUserSignals {
    pub async fn notices(&self, owner: UserId) -> Result<Vec<Notice>> {
        Ok(sqlx::query_as(
            "SELECT id,call_id,kind,created_at FROM notices
            WHERE owner_id=$1 ORDER BY id DESC LIMIT 100",
        )
        .bind(owner.get())
        .fetch_all(&self.ordinary)
        .await?)
    }
}

impl PgReconciliation {
    pub async fn window_checks(&self, actor: &access::Actor) -> Result<Vec<WindowCheck>> {
        Ok(sqlx::query_as("SELECT w.id,w.scope_kind,w.dimension,w.used::text,w.held::text,
            r.expected_used::text,r.expected_held::text,(w.used=r.expected_used AND w.held=r.expected_held) matched
            FROM quota_reconciliation r JOIN quota_windows w USING(id)
            CROSS JOIN reconciliation_scope($1,$2) a
            LEFT JOIN grants g ON w.scope_kind='invocation' AND g.id=w.scope_id
            LEFT JOIN subscriptions s ON w.scope_kind='subscription' AND s.id=w.scope_id
            WHERE a.site_wide OR coalesce(g.user_id,s.user_id)=ANY(a.owners)
            ORDER BY matched,w.id").bind(actor.id).bind(actor.revision).fetch_all(&self.ordinary).await?)
    }
}

#[derive(Clone)]
pub struct PgRebuild {
    pub(super) ordinary: PgPool,
}

impl PgRebuild {
    /// A projection update never emits a new money entry. Take the source
    /// mutex before reading the view so that a concurrent C cannot be lost.
    pub async fn rebuild(&self, write: AuthenticatedWrite, user: i64) -> Result<i64> {
        let cmd = Command::authenticated(write, "rebuild", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT owner_id FROM wallets WHERE owner_id=$1 FOR UPDATE")
                .bind(user)
                .fetch_one(&mut *w.tx)
                .await?;
            sqlx::query(
                "WITH repaired AS (INSERT INTO projection_repairs
                SELECT $1,owner_id,booked,held,expected_booked,expected_held
                FROM wallet_reconciliation WHERE owner_id=$2 RETURNING new_booked,new_held)
                UPDATE wallets SET booked=new_booked,held=new_held FROM repaired WHERE owner_id=$2",
            )
            .bind(w.id)
            .bind(user)
            .execute(&mut *w.tx)
            .await?;
        }
        w.commit().await
    }

    pub async fn archive(&self, write: AuthenticatedWrite, until: Time) -> Result<i64> {
        let cmd = Command::authenticated(write, "archive", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE operations SET archived_at=clock_timestamp()
                WHERE archived_at IS NULL AND completed_at<$1 AND completed_at<now()",
            )
            .bind(until)
            .execute(&mut *w.tx)
            .await?;
        }
        w.commit().await
    }

    pub async fn rebuild_window(&self, write: AuthenticatedWrite, window: i64) -> Result<i64> {
        let cmd = Command::authenticated(write, "rebuild_window", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT id FROM quota_windows WHERE id=$1 FOR UPDATE")
                .bind(window)
                .fetch_one(&mut *w.tx)
                .await?;
            sqlx::query(
                "WITH repaired AS (INSERT INTO window_repairs
                    SELECT $1,id,used,held,expected_used,expected_held
                    FROM quota_reconciliation WHERE id=$2 RETURNING new_used,new_held)
                UPDATE quota_windows SET used=new_used,held=new_held FROM repaired WHERE id=$2",
            )
            .bind(w.id)
            .bind(window)
            .execute(&mut *w.tx)
            .await?;
        }
        w.commit().await
    }
}
