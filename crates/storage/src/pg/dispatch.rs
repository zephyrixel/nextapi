use super::*;
use core_types::{GroupId, UserId};
use gateway::chat::Invocation;

#[derive(sqlx::FromRow)]
pub struct DispatchPolicy {
    pub oauth_only: bool,
    pub privacy_providers: Option<Vec<String>>,
    pub antigravity_only: bool,
    pub min_margin_bps: i32,
    pub buffer_bps: i32,
    pub revision: i64,
}

#[derive(sqlx::FromRow)]
pub struct PublicRule {
    pub cause: String,
    pub public_status: i32,
    pub retry_seconds: Option<i32>,
}

impl PgRouting {
    pub async fn dispatch_policy(&self, group: GroupId) -> Result<DispatchPolicy> {
        Ok(
            sqlx::query_as("SELECT oauth_only,privacy_providers,antigravity_only,min_margin_bps,buffer_bps,revision FROM groups WHERE id=$1")
                .bind(group.get())
                .fetch_one(&self.ordinary)
                .await?,
        )
    }

    pub async fn error_rules(&self, group: GroupId) -> Result<Vec<PublicRule>> {
        Ok(
            sqlx::query_as("SELECT * FROM error_rules WHERE group_id=$1 ORDER BY cause")
                .bind(group.get())
                .fetch_all(&self.ordinary)
                .await?,
        )
    }
}

impl PgRoutingAdmin {
    pub async fn update_dispatch(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        policy: DispatchPolicy,
        rules: Vec<PublicRule>,
    ) -> Result<()> {
        let cmd = Command::authenticated(write, "dispatch", Some(group));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE groups SET min_margin_bps=$2,buffer_bps=$3,oauth_only=$5,privacy_providers=$6,antigravity_only=$7,revision=revision+1 WHERE id=$1 AND revision=$4 RETURNING id")
                .bind(w.id).bind(policy.min_margin_bps).bind(policy.buffer_bps).bind(policy.revision)
                .bind(policy.oauth_only).bind(policy.privacy_providers).bind(policy.antigravity_only)
                .fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
            sqlx::query("DELETE FROM error_rules WHERE group_id=$1")
                .bind(w.id)
                .execute(&mut *w.tx)
                .await?;
            for rule in rules {
                sqlx::query("INSERT INTO error_rules VALUES($1,$2,$3,$4)")
                    .bind(w.id)
                    .bind(rule.cause)
                    .bind(rule.public_status)
                    .bind(rule.retry_seconds)
                    .execute(&mut *w.tx)
                    .await?;
            }
        }
        w.commit().await?;
        Ok(())
    }
}

impl PgPricing {
    pub async fn update_factors(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        users: Vec<UserId>,
        factor: Option<core_types::Amount>,
    ) -> Result<()> {
        let cmd = Command::authenticated(write, "price_factor", Some(group));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let users: Vec<_> = users.into_iter().map(UserId::get).collect();
            sqlx::query("UPDATE groups SET revision=revision+1 WHERE id=$1")
                .bind(w.id)
                .execute(&mut *w.tx)
                .await?;
            let r = sqlx::query(
                "UPDATE memberships SET price_factor=$3 WHERE group_id=$1 AND user_id=ANY($2)",
            )
            .bind(w.id)
            .bind(&users)
            .bind(factor.as_ref().map(numeric))
            .execute(&mut *w.tx)
            .await?;
            if r.rows_affected() != users.len() as u64 {
                return Err(Error::Denied);
            }
        }
        w.commit().await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgDispatch {
    pub(super) ordinary: PgPool,
    pub(super) settlement: PgPool,
}

impl PgDispatch {
    pub async fn refresh_candidates(&self, full: bool) -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT refresh_candidates($1)")
            .bind(full)
            .fetch_one(&self.ordinary)
            .await?)
    }

    pub async fn conversation(&self, i: &Invocation, call: i64, model: &str) -> Result<Vec<u8>> {
        sqlx::query_scalar("SELECT h.sealed FROM conversation_history h JOIN calls c ON c.id=h.call_id
          JOIN attempts a ON a.id=c.output_attempt
          JOIN account_authorizations auth ON auth.account_id=capacity_owner(a.account_id)
            AND auth.binding_id=a.binding_id
          JOIN quotes q ON q.id=c.id WHERE c.id=$1 AND c.user_id=$2 AND c.grant_id=$3 AND c.group_id=$4
            AND c.model=$5 AND q.grant_revision=$6 AND c.state='settled' AND h.expires_at>clock_timestamp()")
            .bind(call).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).bind(model).bind(i.revision)
            .fetch_optional(&self.ordinary).await?.ok_or(Error::Denied)
    }

    pub async fn record_retry(
        &self,
        lease: gateway::chat::Lease,
        cause: &'static str,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE attempts SET cause=$3 WHERE call_id=$1 AND ordinal=$2 AND acceptance='intent'",
        )
        .bind(lease.call.get())
        .bind(lease.generation)
        .bind(cause)
        .execute(&self.settlement)
        .await?;
        Ok(())
    }

    pub async fn report_error(
        &self,
        i: &Invocation,
        cause: &'static str,
        ms: i32,
    ) -> Result<Option<PublicRule>> {
        Ok(sqlx::query_as("WITH recorded AS (INSERT INTO gateway_errors(call_id,user_id,grant_id,group_id,cause,duration_ms)
            VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING)
            SELECT * FROM error_rules WHERE group_id=$4 AND cause=$5")
            .bind(i.id.get()).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).bind(cause).bind(ms)
            .fetch_optional(&self.ordinary).await?)
    }
}
