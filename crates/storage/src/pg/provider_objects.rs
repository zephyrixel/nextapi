use super::*;
use gateway::chat::{Invocation, Lease};

#[derive(Clone)]
pub struct PgProviderObjects {
    pub(super) ordinary: PgPool,
}

#[derive(sqlx::FromRow)]
pub struct Object {
    pub call_id: i64,
    pub model: String,
    pub account_id: i64,
    pub authorization_generation: i64,
    pub upstream: String,
    pub sealed: Vec<u8>,
    pub expires_at: Time,
    pub tokens: Option<i64>,
    pub version: i64,
}

pub enum Change {
    Create {
        kind: &'static str,
        upstream: String,
        sealed: Vec<u8>,
        authorization_generation: i64,
        expires_at: Time,
        tokens: Option<i64>,
    },
    Update {
        id: i64,
        expires_at: Time,
    },
    Delete {
        id: i64,
    },
}
impl Change {
    pub(super) async fn apply(&self, tx: &mut Tx<'_>, lease: Lease) -> Result<()> {
        let call = lease.call.get();
        let account = lease.account.get();
        let result=match self {
            Self::Create{kind,upstream,sealed,authorization_generation,expires_at,tokens}=>sqlx::query(
                "INSERT INTO provider_objects(call_id,kind,account_id,authorization_generation,upstream,sealed,expires_at,tokens)
                 VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
                .bind(call).bind(kind).bind(account).bind(authorization_generation).bind(upstream).bind(sealed).bind(expires_at).bind(tokens)
                .execute(&mut **tx).await?,
            Self::Update{id,expires_at}=>sqlx::query(
                "UPDATE provider_objects SET expires_at=$4,version=version+1,modifying=NULL WHERE call_id=$1 AND modifying=$2 AND account_id=$3")
                .bind(id).bind(call).bind(account).bind(expires_at).execute(&mut **tx).await?,
            Self::Delete{id}=>sqlx::query("DELETE FROM provider_objects WHERE call_id=$1 AND modifying=$2 AND account_id=$3")
                .bind(id).bind(call).bind(account).execute(&mut **tx).await?,
        };
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

impl PgProviderObjects {
    pub async fn objects(
        &self,
        i: &Invocation,
        kind: &str,
        id: Option<i64>,
        before: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Object>> {
        Ok(sqlx::query_as("SELECT o.call_id,c.model,o.account_id,o.authorization_generation,o.upstream,o.sealed,o.expires_at,o.tokens,o.version
            FROM provider_objects o JOIN calls c ON c.id=o.call_id JOIN quotes q ON q.id=c.id
            JOIN account_authorizations a ON a.account_id=capacity_owner(o.account_id) AND a.generation=o.authorization_generation
            JOIN inference_routes r ON r.id=o.account_id AND r.group_id=c.group_id AND r.model=c.model
            WHERE c.user_id=$1 AND c.grant_id=$2 AND c.group_id=$3 AND q.grant_revision=$4 AND c.state='settled'
             AND o.kind=$5 AND ($6::bigint IS NULL OR o.call_id=$6) AND o.expires_at>now() AND o.modifying IS NULL
             AND ($7::bigint IS NULL OR o.call_id<$7)
            ORDER BY o.call_id DESC LIMIT $8")
            .bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).bind(i.revision)
            .bind(kind).bind(id).bind(before).bind(limit).fetch_all(&self.ordinary).await?)
    }

    // Compare-and-set before dispatch. An ambiguous write remains fenced until
    // reconciled, so a lost acknowledgement can never double-charge an extension.
    pub async fn lock_object(&self, id: i64, version: i64, lease: Lease) -> Result<()> {
        let result=sqlx::query("UPDATE provider_objects SET modifying=$1
            WHERE call_id=$2 AND account_id=$3 AND version=$4 AND expires_at>now() AND modifying IS NULL")
            .bind(lease.call.get()).bind(id).bind(lease.account.get()).bind(version).execute(&self.ordinary).await?;
        if result.rows_affected() != 1 {
            return Err(Error::Conflict);
        }
        Ok(())
    }
}

impl PgProviderObjects {
    pub async fn credit_permission(&self, lease: Lease) -> Result<()> {
        sqlx::query(
            "INSERT INTO ai_credit_permissions(attempt_id,credit_type)
            SELECT t.id,'GOOGLE_ONE_AI' FROM attempts t JOIN accounts a ON t.account_id=a.id
            WHERE t.call_id=$1 AND t.ordinal=$2 AND t.account_id=$3 AND t.acceptance='intent'
            AND a.platform='antigravity' RETURNING attempt_id",
        )
        .bind(lease.call.get())
        .bind(lease.generation)
        .bind(lease.account.get())
        .fetch_one(&self.ordinary)
        .await?;
        Ok(())
    }

    pub async fn credit_observation(&self, lease: Lease, units: u64) -> Result<()> {
        sqlx::query("UPDATE ai_credit_permissions p SET consumed=$4::bigint FROM attempts a
            WHERE a.id=p.attempt_id AND a.call_id=$1 AND a.ordinal=$2 AND a.account_id=$3 AND p.consumed IS NULL RETURNING p.attempt_id")
            .bind(lease.call.get()).bind(lease.generation).bind(lease.account.get()).bind(i64::try_from(units).map_err(|_|Error::Invalid)?)
            .fetch_one(&self.ordinary).await?;
        Ok(())
    }
}
