//! Borrow the call transaction. Funding selection and window arithmetic are in ledger.
use super::*;
use ::ledger::{Billable, Funding, FundingMode, HoldAdjustment, HoldPlan};
use core_types::{AccountId, Amount, UserId};

pub(super) struct Reservation {
    pub(super) funding: Funding,
    pub(super) windows: Vec<i64>,
}

pub(super) async fn reserve(
    tx: &mut Tx<'_>,
    invocation: &gateway::call::Invocation,
    account: AccountId,
    grant_window: Option<i64>,
    enforce_grant_window: bool,
    plan: &HoldPlan,
) -> Result<Reservation> {
    let mut windows = Vec::new();
    let funding = match plan.funding {
        FundingMode::MeterOnly => Funding::MeterOnly,
        FundingMode::Billable => {
            let payer = Billable::locked(lock_wallet(tx, invocation.user).await?, invocation.group)
                .ok_or(Error::Denied)?;
            let expired = sqlx::query_scalar(
                "SELECT EXISTS (
                SELECT FROM reviews r JOIN calls c ON c.id=r.call_id JOIN holds h ON h.id=c.id
                WHERE c.user_id=$1 AND r.resolved_at IS NULL AND NOT h.active
            )",
            )
            .bind(invocation.user.get())
            .fetch_one(&mut **tx)
            .await?;
            let payer = payer.clear_review(expired).ok_or(Error::Denied)?;
            let root: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM subscriptions WHERE user_id=$1 AND group_id=$2
             AND revoked_at IS NULL AND valid_until>clock_timestamp() FOR UPDATE",
            )
            .bind(invocation.user.get())
            .bind(invocation.group.get())
            .fetch_optional(&mut **tx)
            .await?;
            if let Some(root) = root {
                windows = sqlx::query_scalar(
                    "WITH t AS MATERIALIZED (SELECT clock_timestamp() AS at)
                 SELECT id FROM quota_windows,t WHERE scope_kind='subscription' AND scope_id=$1
                 AND starts_at<=t.at AND t.at<ends_at",
                )
                .bind(root)
                .fetch_all(&mut **tx)
                .await?;
            }
            payer
                .fund(root.map(TryInto::try_into).transpose()?, &windows)
                .ok_or(Error::Denied)?
        }
    };
    if let Some(user) = funding.wallet() {
        hold_wallet(tx, user.get(), &plan.target)
            .await?
            .then_some(())
            .ok_or(Error::Denied)?;
    }
    let grant = plan
        .funding
        .grant_limit(invocation.grant, enforce_grant_window);
    let hard = hard_windows(tx, grant.map(core_types::GrantId::get), account).await?;
    // Preserve historical hold line numbering.
    if plan.funding == FundingMode::MeterOnly {
        windows.extend(hard);
        windows.extend(grant_window);
    } else {
        windows.extend(grant_window);
        windows.extend(hard);
    }
    if !windows.is_empty() {
        lock_windows(tx, &windows).await?;
        let at = clock(tx).await?;
        charge_windows(tx, &windows, &plan.target, at, false).await?;
    }
    Ok(Reservation { funding, windows })
}

async fn clock(tx: &mut Tx<'_>) -> Result<Time> {
    Ok(sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut **tx)
        .await?)
}

async fn lock_wallet(tx: &mut Tx<'_>, user: UserId) -> Result<Option<UserId>> {
    Ok(
        sqlx::query_scalar::<_, i64>("SELECT owner_id FROM wallets WHERE owner_id=$1 FOR UPDATE")
            .bind(user.get())
            .fetch_optional(&mut **tx)
            .await?
            .map(|_| user),
    )
}

pub(super) async fn hold_wallet(tx: &mut Tx<'_>, owner: i64, amount: &Amount) -> Result<bool> {
    let changed =
        sqlx::query("UPDATE wallets SET held=held+$2 WHERE owner_id=$1 AND booked-held >= $2")
            .bind(owner)
            .bind(numeric(amount))
            .execute(&mut **tx)
            .await?
            .rows_affected();
    Ok(changed == 1)
}

async fn lock_windows(tx: &mut Tx<'_>, ids: &[i64]) -> Result<()> {
    sqlx::query("SELECT id FROM quota_windows WHERE id=ANY($1) ORDER BY id FOR UPDATE")
        .bind(ids)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn charge_windows(
    tx: &mut Tx<'_>,
    ids: &[i64],
    amount: &Amount,
    at: Time,
    finite: bool,
) -> Result<()> {
    let changed = sqlx::query(
        "UPDATE quota_windows SET held=held+$2 WHERE id=ANY($1)
         AND used+held+$2<=ceiling AND starts_at<=$3
         AND ($3<ends_at OR (ends_at IS NULL AND NOT $4))",
    )
    .bind(ids)
    .bind(numeric(amount))
    .bind(at)
    .bind(finite)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if changed != ids.len() as u64 {
        return Err(Error::Denied);
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct HardLimit {
    id: i64,
    scope_kind: String,
    scope_id: i64,
    dimension: String,
    anchor: Time,
    ceiling: sqlx::types::BigDecimal,
}

async fn hard_windows(tx: &mut Tx<'_>, grant: Option<i64>, account: AccountId) -> Result<Vec<i64>> {
    // The account's platform takes precedence. Policy writes lock this same root.
    let platform: i64 = sqlx::query_scalar(
        "SELECT p.id FROM platforms p JOIN accounts a ON p.name=a.platform WHERE a.id=$1 FOR SHARE OF p",
    ).bind(account.get()).fetch_one(&mut **tx).await?;
    let at = clock(tx).await?;
    let rules: Vec<HardLimit> = sqlx::query_as(
        "SELECT id,scope_kind,scope_id,dimension,anchor,ceiling FROM hard_limits
         WHERE (scope_kind='invocation' AND scope_id=$1) OR (scope_kind='account' AND scope_id=$2)
            OR (scope_kind='platform' AND scope_id=$3) ORDER BY id",
    )
    .bind(grant)
    .bind(account.get())
    .bind(platform)
    .fetch_all(&mut **tx)
    .await?;
    if rules.is_empty() {
        return Ok(Vec::new());
    }
    let starts = rules
        .iter()
        .map(|r| {
            let (start, end) = ::ledger::windows::hard_window(
                &r.dimension,
                r.anchor.timestamp_micros(),
                at.timestamp_micros(),
            )
            .ok_or(Error::Invalid)?;
            Ok((
                Time::from_timestamp_micros(start).ok_or(Error::Invalid)?,
                Time::from_timestamp_micros(end).ok_or(Error::Invalid)?,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let generations = rules.iter().map(|r| r.id).collect::<Vec<_>>();
    let starts_at = starts.iter().map(|(start, _)| *start).collect::<Vec<_>>();
    let current: std::collections::BTreeMap<i64, i64> = sqlx::query_as(
        "SELECT l.id,w.id FROM unnest($1::bigint[],$2::timestamptz[]) t(generation,starts_at)
         JOIN hard_limits l ON l.id=t.generation JOIN quota_windows w
           ON (w.scope_kind,w.scope_id,w.dimension,w.generation,w.starts_at)=
              (l.scope_kind,l.scope_id,l.dimension,l.id,t.starts_at)",
    )
    .bind(generations)
    .bind(starts_at)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .collect();
    let mut ids = Vec::with_capacity(rules.len());
    for (rule, (start, end)) in rules.into_iter().zip(starts) {
        if let Some(&id) = current.get(&rule.id) {
            ids.push(id);
            continue;
        }
        let inserted = sqlx::query_scalar(
            "INSERT INTO quota_windows(scope_kind,scope_id,dimension,generation,starts_at,ends_at,anchor,ceiling)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT DO NOTHING RETURNING id",
        ).bind(&rule.scope_kind).bind(rule.scope_id).bind(&rule.dimension)
         .bind(rule.id).bind(start).bind(end).bind(rule.anchor).bind(rule.ceiling)
         .fetch_optional(&mut **tx).await?;
        let id = if let Some(id) = inserted {
            id
        } else {
            // Wait for the conflicting insert, then look up its committed row.
            sqlx::query_scalar(
                "SELECT id FROM quota_windows WHERE scope_kind=$1 AND scope_id=$2
                AND dimension=$3 AND generation=$4 AND starts_at=$5",
            )
            .bind(&rule.scope_kind)
            .bind(rule.scope_id)
            .bind(&rule.dimension)
            .bind(rule.id)
            .bind(start)
            .fetch_one(&mut **tx)
            .await?
        };
        ids.push(id);
    }
    Ok(ids)
}

/// The call and policy roots are locked. The original quote and its hold
/// lines remain authoritative even if the subscription has since changed.
pub(super) async fn adjust(
    tx: &mut Tx<'_>,
    call: core_types::CallId,
    rate: &::ledger::Rate,
    bound: u32,
    change: ::ledger::HoldChange,
) -> Result<()> {
    let plan = ::ledger::change_hold(rate, bound, change).map_err(|_| Error::Invalid)?;
    let call = call.get();
    let (owner, current, wallet): (i64, String, bool) = sqlx::query_as(
        "SELECT c.user_id,coalesce(h.extended_to,q.reserved)::text,
           EXISTS(SELECT FROM hold_lines WHERE hold_id=c.id AND owner_id=c.user_id)
         FROM calls c
         JOIN quotes q USING(id) JOIN holds h USING(id) WHERE c.id=$1 AND h.active",
    )
    .bind(call)
    .fetch_one(&mut **tx)
    .await?;
    let owner = owner.try_into()?;
    let current = ::ledger::charge::usd(&current).map_err(|_| Error::Invalid)?;
    let additional = plan.additional(&current).map_err(|_| Error::Invalid)?;
    lock_wallet(tx, owner).await?;
    let new_ids = if let Some(account) = plan.replacement {
        hard_windows(tx, None, account).await?
    } else {
        Vec::new()
    };
    let mut lines: Vec<i64> = sqlx::query_scalar(
        "SELECT window_id FROM hold_lines WHERE hold_id=$1 AND window_id IS NOT NULL",
    )
    .bind(call)
    .fetch_all(&mut **tx)
    .await?;
    let all = lines.iter().chain(&new_ids).copied().collect::<Vec<_>>();
    lock_windows(tx, &all).await?;
    let at = clock(tx).await?;
    if plan.replacement.is_some() {
        let removed: Vec<i64> = sqlx::query_scalar(
            "WITH removed AS (
               DELETE FROM hold_lines l USING quota_windows w WHERE l.window_id=w.id
                 AND l.hold_id=$1 AND w.scope_kind=ANY($2) RETURNING l.window_id,l.amount
             ) UPDATE quota_windows w SET held=w.held-r.amount FROM removed r WHERE w.id=r.window_id RETURNING w.id",
        ).bind(call).bind(&HoldAdjustment::REPLACED_SCOPES[..]).fetch_all(&mut **tx).await?;
        charge_windows(tx, &new_ids, &current, at, true).await?;
        sqlx::query(
            "INSERT INTO hold_lines(hold_id,line_no,window_id,amount)
             SELECT $1,(SELECT coalesce(max(line_no),0) FROM hold_lines WHERE hold_id=$1)+n,
                 id,$3 FROM unnest($2::bigint[]) WITH ORDINALITY w(id,n)",
        )
        .bind(call)
        .bind(&new_ids)
        .bind(numeric(&current))
        .execute(&mut **tx)
        .await?;
        lines.retain(|id| !removed.contains(id));
        lines.extend(new_ids);
    }
    if let Some(amount) = additional {
        if wallet {
            hold_wallet(tx, owner.get(), &amount)
                .await?
                .then_some(())
                .ok_or(Error::Denied)?;
        }
        charge_windows(tx, &lines, &amount, at, false).await?;
        sqlx::query("UPDATE hold_lines SET amount=amount+$2 WHERE hold_id=$1")
            .bind(call)
            .bind(numeric(&amount))
            .execute(&mut **tx)
            .await?;
        sqlx::query("UPDATE holds SET extended_to=$2 WHERE id=$1")
            .bind(call)
            .bind(numeric(&plan.target))
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

pub(super) async fn finalize(
    tx: &mut Tx<'_>,
    call: i64,
    owner: UserId,
    usage: Option<&Amount>,
) -> Result<()> {
    lock_wallet(tx, owner).await?;
    sqlx::query(
        "SELECT w.id FROM quota_windows w JOIN hold_lines l ON l.window_id=w.id
         WHERE l.hold_id=$1 ORDER BY w.id FOR UPDATE OF w",
    )
    .bind(call)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "WITH debit AS (
           UPDATE quota_windows w SET used=used+coalesce($2::numeric,0),
             held=w.held-CASE WHEN h.active THEN l.amount ELSE 0 END
           FROM hold_lines l JOIN holds h ON h.id=l.hold_id
           WHERE l.window_id=w.id AND l.hold_id=$1 RETURNING w.id
         ) INSERT INTO window_entries SELECT id,$1,$2 FROM debit WHERE $2 IS NOT NULL",
    )
    .bind(call)
    .bind(usage.map(numeric))
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "WITH h AS (UPDATE holds SET active=false WHERE id=$1 AND active RETURNING id)
         UPDATE wallets w SET held=w.held-l.amount FROM hold_lines l JOIN h ON h.id=l.hold_id
         WHERE w.owner_id=l.owner_id AND w.owner_id=$2",
    )
    .bind(call)
    .bind(owner.get())
    .execute(&mut **tx)
    .await?;
    Ok(())
}
