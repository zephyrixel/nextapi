pub(super) mod delegation;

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

#[derive(sqlx::FromRow)]
pub struct Grant {
    pub address_policy: Vec<String>,
    pub quota: Option<String>,
    pub id: i64,
    pub label: String,
    pub group_id: i64,
    pub active: bool,
    pub expires_at: Option<Time>,
    pub revision: i64,
}

pub struct NewGrant {
    pub label: String,
    pub group: i64,
    pub expiry: Option<Time>,
    pub quota: Option<core_types::Amount>,
    pub address_policy: Vec<String>,
}

pub struct GrantChange {
    pub address_policy: Option<Vec<String>>,
    pub quota: Option<Option<core_types::Amount>>,
    pub label: Option<String>,
    pub active: Option<bool>,
    pub group: Option<i64>,
    pub expiry: Option<Option<Time>>,
    pub revoke: bool,
}

pub enum Installation {
    Empty,
    NeedsInit,
    Ready,
    Incompatible,
}

impl PgIdentity {
    pub async fn migrate(&self) -> Result<()> {
        MIGRATIONS
            .run(&self.ordinary)
            .await
            .map_err(|_| Error::Unavailable)
    }

    pub async fn initialize(&self, users: &[(String, String)], material: &[u8]) -> Result<bool> {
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
            accounts::provision_user(&mut tx, id).await?;
            if index == 0 {
                sqlx::query("INSERT INTO installation(administrator,rail_material) VALUES($1,$2)")
                    .bind(id)
                    .bind(material)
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

    pub async fn login(&self, name: &str) -> Result<accounts::Login> {
        sqlx::query_as("SELECT id,revision,verifier,password_generation,verified_email FROM users WHERE name=$1 AND enabled")
            .bind(name)
            .fetch_optional(&self.ordinary)
            .await?
            .ok_or(Error::Authentication)
    }

    pub async fn issue(
        &self,
        user: i64,
        revision: i64,
        digest: &[u8],
        old: Option<&[u8]>,
        generation: Option<i64>,
    ) -> Result<Actor> {
        let mut tx = self.ordinary.begin().await?;
        // Serialize session creation and refresh with password rotation.
        sqlx::query(
            "SELECT id FROM users WHERE id=$1 AND enabled AND revision=$2
            AND ($3::bigint IS NULL OR password_generation=$3) FOR SHARE",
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
            SELECT $1,id,revision,now()+interval '8 hours',CASE WHEN $4 THEN now() END FROM users WHERE id=$2 AND revision=$3 AND enabled")
            .bind(digest).bind(user).bind(revision).bind(old.is_none()).execute(&mut *tx).await?;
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

    pub async fn keys(&self, user: i64, id: Option<i64>) -> Result<Vec<Grant>> {
        Ok(sqlx::query_as("SELECT id,label,group_id,active,expires_at,revision,address_policy::text[] address_policy,(SELECT ceiling::text FROM quota_windows WHERE id=grants.window_id) quota FROM grants WHERE user_id=$1 AND ($2::bigint IS NULL OR id=$2::bigint) ORDER BY created_at DESC,id DESC")
            .bind(user).bind(id).fetch_all(&self.ordinary).await?)
    }

    pub async fn create_key(
        &self,
        cmd: Command,
        grant: NewGrant,
        digest: &[u8],
    ) -> Result<(i64, bool)> {
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            let r=sqlx::query("INSERT INTO grants(id,user_id,group_id,label,expires_at,digest,address_policy)
                SELECT $1,user_id,group_id,$4,$5,$6,$7::text[]::cidr[] FROM memberships WHERE user_id=$2 AND group_id=$3 AND ($5::timestamptz IS NULL OR $5>now())")
                .bind(w.id).bind(w.command.actor).bind(grant.group).bind(grant.label).bind(grant.expiry).bind(digest).bind(grant.address_policy).execute(&mut *w.tx).await?;
            if r.rows_affected() != 1 {
                return Err(Error::Forbidden);
            }
        }
        if w.fresh && grant.quota.is_some() {
            entitlements::set_limit(&mut w.tx, w.id, grant.quota).await?
        }
        let fresh = w.fresh;
        Ok((w.commit().await?, fresh))
    }

    pub async fn change_key(
        &self,
        cmd: Command,
        revision: i64,
        change: GrantChange,
    ) -> Result<i64> {
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            let (current, revoked): (i64, bool) = sqlx::query_as(
                "SELECT revision,revoked FROM grants WHERE id=$1 AND user_id=$2 FOR UPDATE",
            )
            .bind(w.id)
            .bind(w.command.actor)
            .fetch_one(&mut *w.tx)
            .await?;
            if current != revision || revoked {
                return Err(Error::Stale);
            }
            if let Some(quota) = change.quota {
                entitlements::set_limit(&mut w.tx, w.id, quota).await?
            }
            sqlx::query("UPDATE grants SET label=coalesce($2,label),active=coalesce($3,active),group_id=coalesce($4,group_id),
                expires_at=CASE WHEN $5 THEN $6 ELSE expires_at END, revoked=$7,address_policy=coalesce($8::text[]::cidr[],address_policy),revision=revision+1 WHERE id=$1")
                .bind(w.id).bind(change.label).bind(change.active).bind(change.group).bind(change.expiry.is_some())
                .bind(change.expiry.flatten()).bind(change.revoke).bind(change.address_policy).execute(&mut *w.tx).await?;
        }
        w.commit().await
    }
}

pub struct Permissions {
    pub scopes: Vec<String>,
    pub batch_groups: Vec<i64>,
    pub review_groups: Vec<i64>,
    pub order_instances: Vec<i64>,
    pub reconciliation_owners: Vec<i64>,
    pub setting_sections: Vec<String>,
}

#[derive(Clone)]
pub struct PgDelegations {
    pub(super) ordinary: PgPool,
}

impl PgDelegations {
    pub async fn delegate(
        &self,
        cmd: Command,
        expected: i64,
        permissions: Permissions,
    ) -> Result<i64> {
        let Permissions {
            mut scopes,
            mut batch_groups,
            mut review_groups,
            mut order_instances,
            mut reconciliation_owners,
            mut setting_sections,
        } = permissions;
        let reads_settings = scopes.iter().any(|s| s == "read_settings");
        let reads_orders = scopes.iter().any(|s| s == "read_orders");
        if scopes.iter().any(|s| s == "reconcile") == reconciliation_owners.is_empty()
            || reads_settings == setting_sections.is_empty()
            || (!reads_settings && scopes.iter().any(|s| s == "settings"))
            || reads_orders == order_instances.is_empty()
            || (!reads_orders && scopes.iter().any(|s| s == "approve_refund"))
            || scopes.iter().any(|s| s == "batch") == batch_groups.is_empty()
            || scopes.iter().any(|s| s == "read_reviews") == review_groups.is_empty()
        {
            return Err(Error::Invalid);
        }
        for ids in [
            &mut batch_groups,
            &mut review_groups,
            &mut order_instances,
            &mut reconciliation_owners,
        ] {
            ids.sort_unstable();
            ids.dedup();
        }
        setting_sections.sort_unstable();
        setting_sections.dedup();
        scopes.sort();
        scopes.dedup();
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
        w.commit().await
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
