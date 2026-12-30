use super::*;

#[derive(sqlx::FromRow)]
pub struct Policy {
    pub media: bool,
    pub team: bool,
    pub free_calls: Option<i32>,
    pub used: i64,
    pub reset_at: Time,
}

impl PgStore {
    pub async fn grok_policy(&self, account: i64) -> Result<Policy> {
        Ok(sqlx::query_as("SELECT g.media, g.team IS NOT NULL team,g.free_calls,g.reset_at,
            (SELECT count(*) FROM grok_usage x
             WHERE x.account_id=g.account_id AND x.started_at>=g.reset_at
             AND EXISTS (SELECT FROM attempts a WHERE a.call_id=x.call_id
                         AND a.account_id=x.account_id AND a.acceptance='accepted')) used
            FROM grok_access g JOIN account_authorizations a ON a.account_id=g.account_id AND a.generation=g.authorization
            WHERE g.account_id=$1").bind(account).fetch_one(&self.ordinary).await?)
    }

    pub async fn set_grok_policy(
        &self,
        cmd: Command,
        revision: i64,
        media: bool,
        team: Option<Vec<u8>>,
        limit: Option<i32>,
        reset: bool,
    ) -> Result<()> {
        let mut w = self.begin_admin(cmd, revision).await?;
        if w.fresh {
            sqlx::query("INSERT INTO grok_access(account_id,authorization,media,team,free_calls)
                SELECT a.id,h.generation,$2,$3,$4 FROM accounts a JOIN account_authorizations h ON a.id=h.account_id
                WHERE a.id=$1 AND a.platform='grok' AND a.enabled FOR SHARE
                ON CONFLICT(account_id) DO UPDATE SET media=$2,team=$3,free_calls=$4,
                reset_at=CASE WHEN $5 OR grok_access.authorization<>excluded.authorization THEN clock_timestamp() ELSE grok_access.reset_at END,
                authorization=excluded.authorization RETURNING account_id")
                .bind(w.id).bind(media).bind(team).bind(limit).bind(reset).fetch_one(&mut *w.tx).await?;
        }
        w.commit().await?;
        Ok(())
    }
}

// Serialized inside the same transaction as the hold and account slot.
// Uncertain executions consume capacity until reviewed. Rejections do not.
pub(super) async fn admit(
    tx: &mut Tx<'_>,
    plan: &gateway::chat::Plan,
    lease: gateway::chat::Lease,
) -> Result<()> {
    let account = lease.account.get();
    let generation = plan.authorization(lease.account).ok_or(Error::Denied)?;
    let (media,limit,start):(bool,Option<i32>,Time)=sqlx::query_as(
        "SELECT media,free_calls,reset_at FROM grok_access WHERE account_id=$1 AND authorization=$2 FOR UPDATE")
        .bind(account).bind(generation).fetch_optional(&mut **tx).await?.ok_or(Error::Denied)?;
    if !media
        && !matches!(
            plan.route().dimension,
            ::ledger::Dimension::TotalTokens | ::ledger::Dimension::SearchSuccess
        )
    {
        return Err(Error::Denied);
    }
    let call = lease.call.get();
    if let Some(max) = limit {
        // Images and manually confirmed attempts need not have an output binding.
        let occupied:i64=sqlx::query_scalar("SELECT count(*) FROM grok_usage x
            WHERE x.account_id=$1 AND x.started_at>=$2 AND x.call_id<>$3
              AND EXISTS (SELECT FROM attempts a WHERE a.call_id=x.call_id
                          AND a.account_id=x.account_id AND a.acceptance<>'rejected')")
            .bind(account).bind(start).bind(call).fetch_one(&mut **tx).await?;
        if occupied >= i64::from(max) {
            return Err(Error::Rate);
        }
    }
    sqlx::query("INSERT INTO grok_usage(call_id,account_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
        .bind(call)
        .bind(account)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
