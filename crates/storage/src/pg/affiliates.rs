use super::*;
use commerce::rebate::{Withdrawal, WithdrawalError, rebate};
use core_types::UserId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct Affiliate {
    user_id: String,
    name: String,
    code: Option<String>,
    basis_points: i32,
    freeze_hours: i32,
    revision: String,
    invited: i64,
    available: String,
    frozen: String,
    earnings: String,
}
#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct Earning {
    id: String,
    kind: String,
    amount: String,
    available_at: String,
    created_at: String,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AffiliateRule {
    pub user_id: String,
    pub revision: String,
    pub code: Option<String>,
    pub basis_points: i32,
    pub freeze_hours: i32,
}

#[derive(Clone)]
pub struct PgAffiliates {
    pub(super) ordinary: PgPool,
}

pub(super) async fn accrue(tx: &mut Tx<'_>, member: i64, order: i64, minor: i64) -> Result<()> {
    let Some((owner,rate,hours))=sqlx::query_as::<_,(i64,i32,i32)>(
        "SELECT a.owner_id,basis_points,freeze_hours FROM affiliates a JOIN referrals USING(owner_id)
        WHERE member_id=$1 AND basis_points>0 FOR UPDATE OF a")
        .bind(member).fetch_optional(&mut **tx).await? else {return Ok(())};
    let base = sqlx::query_scalar::<_, i64>(
        "SELECT principal_minor FROM external_checkouts WHERE order_id=$1",
    )
    .bind(order)
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or(minor);
    let reward = rebate(base, rate).ok_or(Error::Invalid)?;
    sqlx::query("INSERT INTO affiliate_entries(owner_id,kind,source_id,amount,order_id,basis_points,available_at)
        VALUES($1,'reward',$2,$3,$2,$4,clock_timestamp()+make_interval(hours=>$5))")
        .bind(owner).bind(order).bind(numeric(&reward)).bind(rate).bind(hours).execute(&mut **tx).await?;
    Ok(())
}

pub(super) async fn reverse(tx: &mut Tx<'_>, refund: i64, minor: i64) -> Result<()> {
    let Some((owner,order,rate,at,remaining))=sqlx::query_as::<_,(i64,i64,i32,Time,i64)>(
        "SELECT a.owner_id,e.order_id,e.basis_points,e.available_at,
        coalesce((SELECT principal_minor FROM external_checkouts WHERE order_id=r.order_id),
          (SELECT minor_units FROM orders WHERE id=r.order_id))
          - (SELECT coalesce(sum(minor_units),0)::bigint FROM refunds WHERE order_id=r.order_id AND approved_at IS NOT NULL) FROM affiliate_entries e
        JOIN affiliates a USING(owner_id) JOIN refunds r USING(order_id)
        WHERE r.id=$1 AND e.kind='reward' AND e.source_id=r.order_id FOR UPDATE OF a")
        .bind(refund).fetch_optional(&mut **tx).await? else {return Ok(())};
    let Some(change) = commerce::rebate::refund(minor, remaining, rate)? else {
        return Ok(());
    };
    sqlx::query("INSERT INTO affiliate_entries(owner_id,kind,source_id,amount,order_id,basis_points,available_at)
        VALUES($1,'refund',$2,$3,$4,$5,$6)").bind(owner).bind(refund).bind(numeric(&change))
        .bind(order).bind(rate).bind(at).execute(&mut **tx).await?;
    Ok(())
}

impl PgAffiliates {
    pub async fn affiliates(
        &self,
        owner: Option<UserId>,
        after: Option<UserId>,
        search: &str,
    ) -> Result<Vec<Affiliate>> {
        Ok(sqlx::query_as("SELECT * FROM affiliate_summary WHERE ($1::bigint IS NULL OR user_id=$1::text)
          AND user_id::bigint>coalesce($2,0) AND ($3='' OR user_id=$3 OR position(lower($3) in lower(name))>0 OR code=upper($3))
          ORDER BY user_id::bigint LIMIT 50")
          .bind(owner.map(UserId::get)).bind(after.map(UserId::get)).bind(search).fetch_all(&self.ordinary).await?)
    }
    pub async fn earnings(&self, user: UserId, before: Option<i64>) -> Result<Vec<Earning>> {
        Ok(sqlx::query_as("SELECT id::text,kind,amount::text,available_at::text,created_at::text FROM affiliate_entries e
         WHERE owner_id=$1 AND ($2::bigint IS NULL OR id<$2) ORDER BY e.id DESC LIMIT 50")
         .bind(user.get()).bind(before).fetch_all(&self.ordinary).await?)
    }
}

#[derive(Clone)]
pub struct PgAffiliateRules {
    pub(super) ordinary: PgPool,
}

impl PgAffiliateRules {
    pub async fn affiliate_rules(
        &self,
        write: AuthenticatedWrite,
        mut rules: Vec<AffiliateRule>,
        reason: String,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "affiliates", None);
        if !(1..=100).contains(&rules.len()) {
            return Err(Error::Invalid);
        }
        rules.sort_by(|a, b| a.user_id.cmp(&b.user_id));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let mut seen = std::collections::BTreeSet::new();
            for r in rules {
                let owner = r.user_id.parse::<i64>().map_err(|_| Error::Invalid)?;
                let expected = r.revision.parse::<i64>().map_err(|_| Error::Invalid)?;
                if !seen.insert(owner) || expected < 0 {
                    return Err(Error::Invalid);
                }
                let code = r.code.map(|c| c.trim().to_ascii_uppercase());
                let rev: Option<i64> = if expected == 0 {
                    sqlx::query_scalar(
                        "INSERT INTO affiliates(owner_id,code,basis_points,freeze_hours)
                    VALUES($1,$2,$3,$4) ON CONFLICT(owner_id) DO NOTHING RETURNING revision",
                    )
                    .bind(owner)
                    .bind(&code)
                    .bind(r.basis_points)
                    .bind(r.freeze_hours)
                    .fetch_optional(&mut *w.tx)
                    .await?
                } else {
                    sqlx::query_scalar("UPDATE affiliates SET code=$2,basis_points=$3,freeze_hours=$4,revision=revision+1
                    WHERE owner_id=$1 AND revision=$5 RETURNING revision")
                    .bind(owner).bind(&code).bind(r.basis_points).bind(r.freeze_hours).bind(expected).fetch_optional(&mut *w.tx).await?
                };
                sqlx::query("INSERT INTO affiliate_changes(owner_id,revision,actor,reason,code,basis_points,freeze_hours)
                  VALUES($1,$2,$3,$4,$5,$6,$7)").bind(owner).bind(rev.ok_or(Error::Stale)?).bind(w.command.actor)
                  .bind(&reason).bind(code).bind(r.basis_points).bind(r.freeze_hours).execute(&mut *w.tx).await?;
            }
        }
        w.commit().await
    }
}

pub enum Destination {
    Wallet,
    Offline { owner: UserId, receipt: Vec<u8> },
}

#[derive(Clone)]
pub struct PgPayouts {
    pub(super) ordinary: PgPool,
}

impl PgPayouts {
    pub async fn cash_out(
        &self,
        write: AuthenticatedWrite,
        value: core_types::Amount,
        destination: Destination,
    ) -> Result<i64> {
        let cmd = Command::authenticated(
            write,
            match &destination {
                Destination::Wallet => "transfer_rebate",
                Destination::Offline { .. } => "payout",
            },
            None,
        );
        let (user, receipt, withdrawal, mut w) = match destination {
            Destination::Wallet => (
                cmd.actor,
                None,
                Withdrawal::Wallet,
                command::begin(&self.ordinary, cmd).await?,
            ),
            Destination::Offline { owner, receipt } => (
                owner.get(),
                Some(receipt),
                Withdrawal::Offline,
                command::begin_admin(&self.ordinary, cmd).await?,
            ),
        };
        if w.fresh {
            if !Withdrawal::valid_amount(&value) {
                return Err(Error::Invalid);
            }
            // Serialize both destinations with awards and refunds, then read a fresh snapshot.
            sqlx::query("SELECT 1 FROM affiliates WHERE owner_id=$1 FOR UPDATE")
                .bind(user)
                .fetch_optional(&mut *w.tx)
                .await?
                .ok_or(Error::Denied)?;
            let allowed: bool = sqlx::query_scalar(
                "SELECT coalesce(sum(amount),0)>=$2 FROM affiliate_entries
                WHERE owner_id=$1 AND available_at<=clock_timestamp()",
            )
            .bind(user)
            .bind(numeric(&value))
            .fetch_one(&mut *w.tx)
            .await?;
            let credit =
                withdrawal
                    .wallet_credit(&value, allowed)
                    .map_err(|error| match error {
                        WithdrawalError::InvalidAmount => Error::Invalid,
                        WithdrawalError::Insufficient => Error::Denied,
                    })?;
            let settlement = if let Some(amount) = credit {
                Some(ledger::post(&mut w.tx, user, "affiliate", w.id, "transfer", amount).await?)
            } else {
                None
            };
            sqlx::query("INSERT INTO affiliate_entries(owner_id,kind,source_id,amount,available_at,receipt,settlement_id)
               VALUES($1,$2,$3,-$4::numeric,clock_timestamp(),$5,$6)").bind(user).bind(withdrawal.label()).bind(w.id)
               .bind(numeric(&value)).bind(receipt).bind(settlement).execute(&mut *w.tx).await?;
        }
        w.commit().await
    }
}
