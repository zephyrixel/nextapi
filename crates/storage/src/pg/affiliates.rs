use super::*;
use ::ledger::WalletSource;
use application::{rebates::Read, write::Failure};
use commerce::rebate::{Affiliate, Destination, Earning, Rule};
use commerce::rebate::{rebate, reward_base};
use core_types::UserId;
use sqlx::Row as _;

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
    .await?;
    let reward = rebate(reward_base(minor, base), rate).ok_or(Error::Invalid)?;
    sqlx::query("INSERT INTO affiliate_entries(owner_id,kind,source_id,amount,order_id,basis_points,available_at)
        VALUES($1,'reward',$2,$3,$2,$4,clock_timestamp()+make_interval(hours=>$5))")
        .bind(owner).bind(order).bind(numeric(&reward)).bind(rate).bind(hours).execute(&mut **tx).await?;
    Ok(())
}

pub(super) async fn reverse(tx: &mut Tx<'_>, refund: i64, minor: i64) -> Result<()> {
    let Some((owner,order,rate,at,credit,principal,refunded))=sqlx::query_as::<_,(i64,i64,i32,Time,i64,Option<i64>,i64)>(
        "SELECT a.owner_id,e.order_id,e.basis_points,e.available_at,
        o.minor_units,x.principal_minor,
        (SELECT coalesce(sum(minor_units),0)::bigint FROM refunds WHERE order_id=r.order_id AND approved_at IS NOT NULL)
        FROM affiliate_entries e JOIN affiliates a USING(owner_id) JOIN refunds r USING(order_id)
        JOIN orders o ON o.id=r.order_id LEFT JOIN external_checkouts x ON x.order_id=r.order_id
        WHERE r.id=$1 AND e.kind='reward' AND e.source_id=r.order_id FOR UPDATE OF a")
        .bind(refund).fetch_optional(&mut **tx).await? else {return Ok(())};
    let Some(change) =
        commerce::rebate::refund(minor, reward_base(credit, principal), refunded, rate)?
    else {
        return Ok(());
    };
    sqlx::query("INSERT INTO affiliate_entries(owner_id,kind,source_id,amount,order_id,basis_points,available_at)
        VALUES($1,'refund',$2,$3,$4,$5,$6)").bind(owner).bind(refund).bind(numeric(&change))
        .bind(order).bind(rate).bind(at).execute(&mut **tx).await?;
    Ok(())
}

impl Read for PgAffiliates {
    async fn affiliates(
        &self,
        owner: Option<UserId>,
        after: Option<UserId>,
        search: &str,
    ) -> std::result::Result<Vec<Affiliate>, Failure> {
        Ok(sqlx::query("SELECT user_id::bigint,name,code,basis_points,freeze_hours,revision::bigint,invited,available,frozen,earnings FROM affiliate_summary WHERE ($1::bigint IS NULL OR user_id=$1::text)
          AND user_id::bigint>coalesce($2,0) AND ($3='' OR user_id=$3 OR position(lower($3) in lower(name))>0 OR code=upper($3))
          ORDER BY user_id::bigint LIMIT 50")
          .bind(owner.map(UserId::get)).bind(after.map(UserId::get)).bind(search).try_map(|row| Ok(Affiliate {
                user_id: row.try_get("user_id")?,
                name: row.try_get("name")?,
                code: row.try_get("code")?,
                basis_points: row.try_get("basis_points")?,
                freeze_hours: row.try_get("freeze_hours")?,
                revision: row.try_get("revision")?,
                invited: row.try_get("invited")?,
                available: row.try_get("available")?,
                frozen: row.try_get("frozen")?,
                earnings: row.try_get("earnings")?,
            })).fetch_all(&self.ordinary).await.map_err(Error::from)?)
    }
    async fn earnings(
        &self,
        user: UserId,
        before: Option<i64>,
    ) -> std::result::Result<Vec<Earning>, Failure> {
        let rows = sqlx::query_as("SELECT id,kind,amount::text,available_at::text,created_at::text FROM affiliate_entries e
         WHERE owner_id=$1 AND ($2::bigint IS NULL OR id<$2) ORDER BY e.id DESC LIMIT 50")
         .bind(user.get()).bind(before).fetch_all(&self.ordinary).await.map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(|(id, kind, amount, available_at, created_at)| Earning {
                id,
                kind,
                amount,
                available_at,
                created_at,
            })
            .collect())
    }
}

#[derive(Clone)]
pub struct PgAffiliateRules {
    pub(super) ordinary: PgPool,
}

impl PgAffiliateRules {
    pub async fn affiliate_rules(
        self,
        (write, rules, reason): (AuthenticatedWrite, Vec<Rule>, String),
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "affiliates", None);
        let rules = commerce::rebate::order_rules(rules).ok_or(Failure::Invalid)?;
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            for r in commerce::rebate::checked_rules(rules).ok_or(Failure::Invalid)? {
                let owner = r.user_id;
                let expected = r.revision;
                let code = r.code;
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
                    .await
                    .map_err(Error::from)?
                } else {
                    sqlx::query_scalar("UPDATE affiliates SET code=$2,basis_points=$3,freeze_hours=$4,revision=revision+1
                    WHERE owner_id=$1 AND revision=$5 RETURNING revision")
                    .bind(owner).bind(&code).bind(r.basis_points).bind(r.freeze_hours).bind(expected).fetch_optional(&mut *w.tx).await.map_err(Error::from)?
                };
                sqlx::query("INSERT INTO affiliate_changes(owner_id,revision,actor,reason,code,basis_points,freeze_hours)
                  VALUES($1,$2,$3,$4,$5,$6,$7)").bind(owner).bind(rev.ok_or(Error::Stale)?).bind(w.command.actor)
                  .bind(&reason).bind(code).bind(r.basis_points).bind(r.freeze_hours).execute(&mut *w.tx).await.map_err(Error::from)?;
            }
        }
        Ok(w.commit().await?)
    }
}

#[derive(Clone)]
pub struct PgPayouts {
    pub(super) ordinary: PgPool,
}

impl PgPayouts {
    pub async fn cash_out(
        self,
        (write, value, destination): (AuthenticatedWrite, core_types::Amount, Destination),
    ) -> std::result::Result<i64, Failure> {
        let mut w = match &destination {
            Destination::Wallet => {
                command::begin(
                    &self.ordinary,
                    Command::authenticated(write, "transfer_rebate", None),
                )
                .await?
            }
            Destination::Offline { .. } => {
                command::begin_admin(
                    &self.ordinary,
                    Command::authenticated(write, "payout", None),
                )
                .await?
            }
        };
        if w.fresh {
            let withdrawal = destination
                .withdrawal(w.command.actor, value)
                .ok_or(Failure::Invalid)?;
            let user = withdrawal.owner;
            // Serialize both destinations with awards and refunds, then read a fresh snapshot.
            sqlx::query("SELECT 1 FROM affiliates WHERE owner_id=$1 FOR UPDATE")
                .bind(user)
                .fetch_optional(&mut *w.tx)
                .await
                .map_err(Error::from)?
                .ok_or(Error::Denied)?;
            let allowed: bool = sqlx::query_scalar(
                "SELECT coalesce(sum(amount),0)+$2>=0 FROM affiliate_entries
                WHERE owner_id=$1 AND available_at<=clock_timestamp()",
            )
            .bind(user)
            .bind(numeric(&withdrawal.debit))
            .fetch_one(&mut *w.tx)
            .await
            .map_err(Error::from)?;
            if !allowed {
                return Err(Failure::Denied);
            }
            let settlement = if let Some(amount) = &withdrawal.wallet_credit {
                Some(ledger::post(&mut w.tx, user, WalletSource::Affiliate(w.id), amount).await?)
            } else {
                None
            };
            sqlx::query("INSERT INTO affiliate_entries(owner_id,kind,source_id,amount,available_at,receipt,settlement_id)
               VALUES($1,$2,$3,$4,clock_timestamp(),$5,$6)").bind(user).bind(withdrawal.kind).bind(w.id)
               .bind(numeric(&withdrawal.debit)).bind(withdrawal.receipt).bind(settlement).execute(&mut *w.tx).await.map_err(Error::from)?;
        }
        Ok(w.commit().await?)
    }
}
