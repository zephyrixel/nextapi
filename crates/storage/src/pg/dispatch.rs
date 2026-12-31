use super::*;
use gateway::chat::Invocation;

impl catalog::Catalog {
    pub fn apply_margin(&mut self, factor: &str) -> Result<()> {
        let factor = ::ledger::charge::usd(factor).map_err(|_| Error::Invalid)?;
        let max = factor.atoms() * i128::from(10000 - self.margin);
        let mut allowed = Vec::new();
        for &account in &self.selection.candidates {
            if self.costs.get(&account).ok_or(Error::Denied)?.atoms() * 10000 <= max {
                allowed.push(account)
            } else {
                self.selection.excluded.push(account)
            }
        }
        self.selection.candidates = allowed;
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
pub struct DispatchPolicy {
    pub oauth_only: bool,
    pub privacy_providers: Option<Vec<String>>,
    pub antigravity_only: bool,
    pub min_margin_bps: i32,
    pub buffer_bps: i32,
    pub revision: i64,
}

impl PgStore {
    pub async fn refresh_candidates(&self, full: bool) -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT refresh_candidates($1)")
            .bind(full)
            .fetch_one(&self.ordinary)
            .await?)
    }
    pub async fn dispatch_policy(&self, group: i64) -> Result<DispatchPolicy> {
        Ok(
            sqlx::query_as("SELECT oauth_only,privacy_providers,antigravity_only,min_margin_bps,buffer_bps,revision FROM groups WHERE id=$1")
                .bind(group)
                .fetch_one(&self.ordinary)
                .await?,
        )
    }
    pub async fn update_dispatch(
        &self,
        cmd: Command,
        admin_revision: i64,
        policy: DispatchPolicy,
        rules: Vec<PublicRule>,
    ) -> Result<()> {
        let mut w = self.begin_admin(cmd, admin_revision).await?;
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
    pub async fn update_factors(
        &self,
        cmd: Command,
        admin_revision: i64,
        users: &[i64],
        factor: Option<core_types::Amount>,
    ) -> Result<()> {
        let mut w = self.begin_admin(cmd, admin_revision).await?;
        if w.fresh {
            sqlx::query("UPDATE groups SET revision=revision+1 WHERE id=$1")
                .bind(w.id)
                .execute(&mut *w.tx)
                .await?;
            let r = sqlx::query(
                "UPDATE memberships SET price_factor=$3 WHERE group_id=$1 AND user_id=ANY($2)",
            )
            .bind(w.id)
            .bind(users)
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

    pub async fn personalize(
        &self,
        c: &mut catalog::Catalog,
        i: &Invocation,
        previous: Option<i64>,
        affinity: Option<&[u8]>,
    ) -> Result<()> {
        let (factor,account):(String,Option<i64>)=sqlx::query_as("SELECT (coalesce(m.price_factor,1)*(SELECT factor FROM tariff_at($2,now())))::ledger_amount::text,
            (SELECT a.account_id FROM calls c JOIN quotes q ON q.id=c.id JOIN attempts a ON a.id=c.output_attempt
             WHERE c.user_id=$1 AND c.grant_id=$3 AND c.group_id=$2 AND c.model=$4 AND q.grant_revision=$5
               AND c.state='settled' AND (c.id=$6 OR ($6 IS NULL AND q.affinity=$7 AND q.created_at>now()-interval '1 hour'))
             ORDER BY q.created_at DESC LIMIT 1)
            FROM memberships m WHERE m.user_id=$1 AND m.group_id=$2")
            .bind(i.user.get()).bind(i.group.get()).bind(i.grant.get()).bind(&c.route.model)
            .bind(i.revision).bind(previous).bind(affinity)
            .fetch_one(&self.ordinary).await?;
        c.apply_margin(&factor)?;
        if let Some(id) = account {
            c.selection.prefer(id.try_into()?, previous.is_some())
        } else if previous.is_some() {
            return Err(Error::Denied);
        }
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
pub struct PublicRule {
    pub cause: String,
    pub public_status: i32,
    pub retry_seconds: Option<i32>,
}
impl PgStore {
    pub async fn error_rules(&self, group: i64) -> Result<Vec<PublicRule>> {
        Ok(
            sqlx::query_as("SELECT * FROM error_rules WHERE group_id=$1 ORDER BY cause")
                .bind(group)
                .fetch_all(&self.ordinary)
                .await?,
        )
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
