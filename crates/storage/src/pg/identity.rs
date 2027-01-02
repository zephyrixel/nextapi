use access::policy::Permissions;
use access::session::Login;
pub(super) mod delegation;
pub(super) mod members;

use super::*;
use access::Actor;
use sqlx::{Row, postgres::PgRow};

/// Session reads do not confer access to the wallet or identity writes.
///
/// ```compile_fail,E0599
/// async fn read_wallet(identity: &storage::PgIdentity) {
///     identity.wallet(1).await.unwrap();
/// }
/// ```
#[derive(Clone)]
pub struct PgIdentity {
    pub(super) ordinary: PgPool,
}

impl PgIdentity {
    pub async fn load(&self, digest: &[u8]) -> Result<Actor> {
        session(&self.ordinary, digest).await
    }
}

async fn session(pool: &PgPool, digest: &[u8]) -> Result<Actor> {
    sqlx::query(&format!(
        "{ACTOR_COLUMNS} FROM sessions s JOIN users u ON u.id=s.user_id
        WHERE digest=$1 AND s.expires_at>clock_timestamp() AND u.enabled AND s.revision=u.revision"
    ))
    .bind(digest)
    .try_map(|row| actor(&row))
    .fetch_optional(pool)
    .await?
    .ok_or(Error::Authentication)
}

pub(super) fn actor(row: &PgRow) -> sqlx::Result<Actor> {
    Ok(Actor {
        avatar: row.try_get("avatar")?,
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        display_name: row.try_get("display_name")?,
        password_generation: row.try_get("password_generation")?,
        revision: row.try_get("revision")?,
        admin: row.try_get("admin")?,
        scopes: row.try_get("scopes")?,
        batch_groups: row.try_get("batch_groups")?,
        review_groups: row.try_get("review_groups")?,
        order_instances: row.try_get("order_instances")?,
        reconciliation_owners: row.try_get("reconciliation_owners")?,
        setting_sections: row.try_get("setting_sections")?,
        groups: row.try_get("groups")?,
    })
}

impl PgIdentity {
    pub async fn login(&self, name: &str) -> Result<Login> {
        sqlx::query("SELECT id,revision,verifier,password_generation,verified_email FROM users WHERE name=$1 AND enabled")
            .bind(name)
            .try_map(|row| Ok(Login { id: row.try_get("id")?, revision: row.try_get("revision")?, verifier: row.try_get("verifier")?, password_generation: row.try_get("password_generation")?, verified_email: row.try_get("verified_email")? })).fetch_optional(&self.ordinary)
            .await?
            .ok_or(Error::Authentication)
    }

    pub async fn issue_request(
        &self,
        request: &access::session::SessionRequest,
        digest: &[u8],
    ) -> Result<Actor> {
        let user = request.user;
        let revision = request.revision;
        let generation = request.generation;
        let old = request.previous_session();
        let mut tx = self.ordinary.begin().await?;
        // Serialize session creation and refresh with password rotation.
        sqlx::query(
            "SELECT id FROM users WHERE id=$1 AND enabled AND revision=$2
            AND password_generation=$3 FOR SHARE",
        )
        .bind(user)
        .bind(revision)
        .bind(generation)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Authentication)?;
        if let Some(old) = old {
            let deleted=sqlx::query("DELETE FROM sessions WHERE digest=$1 AND user_id=$2 AND expires_at>clock_timestamp()")
                .bind(old).bind(user).execute(&mut *tx).await?;
            if deleted.rows_affected() != 1 {
                return Err(Error::Authentication);
            }
        }
        sqlx::query("INSERT INTO sessions(digest,user_id,revision,expires_at,authenticated_at)
            SELECT $1,id,revision,now()+$5::integer * interval '1 second',CASE WHEN $4 THEN now() END FROM users WHERE id=$2 AND revision=$3 AND enabled")
            .bind(digest).bind(user).bind(revision).bind(request.first_authentication()).bind(access::session::LIFETIME_SECONDS as i32).execute(&mut *tx).await?;
        tx.commit().await?;
        session(&self.ordinary, digest).await
    }

    pub async fn logout(&self, digest: &[u8]) -> Result<()> {
        sqlx::query("DELETE FROM sessions WHERE digest=$1")
            .bind(digest)
            .execute(&self.ordinary)
            .await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgDelegations {
    pub(super) ordinary: PgPool,
}

impl PgDelegations {
    pub async fn delegate(
        self,
        (write, user, expected, permissions): (AuthenticatedWrite, i64, i64, Permissions),
    ) -> Result<i64> {
        let next = expected.checked_add(1).ok_or(Error::Invalid)?;
        let cmd = Command::authenticated(write, "delegate", Some(user));
        let Permissions {
            scopes,
            batch_groups,
            review_groups,
            order_instances,
            reconciliation_owners,
            setting_sections,
        } = permissions.checked().ok_or(Error::Invalid)?;
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("WITH previous AS MATERIALIZED (
                SELECT id,scopes FROM users WHERE id=$1 AND revision=$2 AND enabled AND NOT admin FOR UPDATE
            ), changed AS (
                UPDATE users u SET scopes=$3,revision=u.revision+1 FROM previous p WHERE p.id=u.id
                RETURNING u.id,u.revision,p.scopes,u.scopes AS granted
            ), recorded AS (
                INSERT INTO authority_changes(subject,revision,actor,previous,granted)
                SELECT id,revision,$4,scopes,granted FROM changed RETURNING subject,revision
            ), assigned AS (
                INSERT INTO batch_groups SELECT subject,revision,unnest($5::bigint[]) FROM recorded
            ), reviews AS (
                INSERT INTO review_groups SELECT subject,revision,unnest($6::bigint[]) FROM recorded
            ), instances AS (
                INSERT INTO order_instances SELECT subject,revision,unnest($7::bigint[]) FROM recorded
            ), owners AS (
                INSERT INTO reconciliation_owners SELECT subject,revision,unnest($8::bigint[]) FROM recorded
            ), sections AS (
                INSERT INTO setting_sections SELECT subject,revision,unnest($9::text[]) FROM recorded
            ) SELECT subject FROM recorded")
                .bind(w.id).bind(expected).bind(scopes).bind(w.command.actor).bind(batch_groups).bind(review_groups).bind(order_instances).bind(reconciliation_owners).bind(setting_sections)
                .fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(next)
    }
}

pub(super) const ACTOR_COLUMNS:&str="SELECT u.id,u.name,u.avatar,u.display_name,u.password_generation,u.revision,u.admin,u.scopes,
            ARRAY(SELECT group_id FROM batch_groups WHERE subject=u.id AND revision=u.revision ORDER BY group_id) AS batch_groups,
            ARRAY(SELECT group_id FROM review_groups WHERE subject=u.id AND revision=u.revision ORDER BY group_id) AS review_groups,
            ARRAY(SELECT instance_id FROM order_instances WHERE subject=u.id AND revision=u.revision ORDER BY instance_id) AS order_instances,
            ARRAY(SELECT section FROM setting_sections WHERE subject=u.id AND revision=u.revision ORDER BY section) AS setting_sections,
            ARRAY(SELECT owner_id FROM reconciliation_owners WHERE subject=u.id AND revision=u.revision ORDER BY owner_id) AS reconciliation_owners,
            ARRAY(SELECT group_id FROM memberships WHERE user_id=u.id ORDER BY group_id) AS groups
";

pub(super) async fn provision_user(tx: &mut Tx<'_>, user: i64) -> Result<()> {
    let opening = ::ledger::charge::usd_minor(0).map_err(|_| Error::Invalid)?;
    sqlx::query("INSERT INTO wallets(owner_id,currency,booked,held) VALUES($1,$2,$3,$3)")
        .bind(user)
        .bind(opening.currency().code())
        .bind(numeric(&opening))
        .execute(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO capacity VALUES('user',$1,$2,$3)")
        .bind(user)
        .bind(pool::capacity::INITIAL_USER_CAPACITY)
        .bind(pool::capacity::INITIAL_USER_RPM)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
