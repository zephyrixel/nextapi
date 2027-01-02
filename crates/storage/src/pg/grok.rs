use super::*;

use application::resources::connectors::{Access, Change};
#[derive(Clone)]
pub struct PgGrok {
    pub(super) ordinary: PgPool,
}

impl PgGrok {
    pub async fn grok_policy(self, account: i64) -> Result<Access> {
        let (media,team,free_calls,reset_at,used)=sqlx::query_as("SELECT g.media, g.team IS NOT NULL team,g.free_calls,g.reset_at,
            (SELECT count(*) FROM grok_usage x
             WHERE x.account_id=g.account_id AND x.started_at>=g.reset_at
             AND EXISTS (SELECT FROM attempts a WHERE a.call_id=x.call_id
                         AND capacity_owner(a.account_id)=x.account_id AND a.acceptance='accepted')) used
            FROM grok_access g JOIN account_authorizations a ON a.account_id=g.account_id AND a.generation=g.authorization_generation
            WHERE g.account_id=capacity_owner($1)").bind(account).fetch_one(&self.ordinary).await?;
        Ok(Access {
            media,
            team,
            free_calls,
            used,
            reset_at,
        })
    }

    pub async fn set_grok_policy(self, change: Change) -> Result<()> {
        let Change {
            write,
            account,
            media,
            team,
            limit,
            reset,
        } = change;
        let cmd = Command::authenticated(write, "grok_policy", Some(account));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("INSERT INTO grok_access(account_id,authorization_generation,media,team,free_calls)
                SELECT a.id,h.generation,$2,$3,$4 FROM accounts a JOIN account_authorizations h ON a.id=h.account_id
                WHERE a.id=$1 AND a.platform='grok' AND a.enabled FOR SHARE
                ON CONFLICT(account_id) DO UPDATE SET media=$2,team=$3,free_calls=$4,
                reset_at=CASE WHEN $5 OR grok_access.authorization_generation<>excluded.authorization_generation THEN clock_timestamp() ELSE grok_access.reset_at END,
                authorization_generation=excluded.authorization_generation RETURNING account_id")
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
    let (owner,media,limit,start):(i64,bool,Option<i32>,Time)=sqlx::query_as(
        "SELECT account_id,media,free_calls,reset_at FROM grok_access WHERE account_id=capacity_owner($1) AND authorization_generation=$2 FOR UPDATE")
        .bind(account).bind(generation).fetch_optional(&mut **tx).await?.ok_or(Error::Denied)?;
    if !media
        && !matches!(
            plan.route().meter.dimension(),
            ::ledger::Dimension::TotalTokens | ::ledger::Dimension::SearchSuccess
        )
    {
        return Err(Error::Denied);
    }
    let call = lease.call.get();
    if let Some(max) = limit {
        // Images and manually confirmed attempts need not have an output binding.
        let occupied: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM grok_usage x
            WHERE x.account_id=$1 AND x.started_at>=$2 AND x.call_id<>$3
              AND EXISTS (SELECT FROM attempts a WHERE a.call_id=x.call_id
                          AND capacity_owner(a.account_id)=x.account_id AND a.acceptance<>'rejected')",
        )
        .bind(owner)
        .bind(start)
        .bind(call)
        .fetch_one(&mut **tx)
        .await?;
        if occupied >= i64::from(max) {
            return Err(Error::Rate);
        }
    }
    sqlx::query("INSERT INTO grok_usage(call_id,account_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
        .bind(call)
        .bind(owner)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
