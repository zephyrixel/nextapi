use super::*;
use core_types::{GroupId, UserId};

#[derive(sqlx::FromRow)]
pub struct Announcement {
    pub id: i64,
    pub group_id: Option<i64>,
    pub title: String,
    pub body: String,
    pub revision: i64,
    pub expires_at: Time,
    pub seen: bool,
    pub readers: Option<i64>,
}

pub struct Publication {
    pub group: Option<GroupId>,
    pub title: String,
    pub body: String,
    pub expires: Time,
    pub revision: Option<i64>,
}

#[derive(Clone)]
pub struct PgCommunity {
    pub(super) ordinary: PgPool,
}

impl PgCommunity {
    pub async fn announcements(&self, user: i64, admin: bool) -> Result<Vec<Announcement>> {
        Ok(sqlx::query_as("SELECT a.*, r.read_at IS NOT NULL AS seen,
            CASE WHEN $2 THEN (SELECT count(*) FROM announcement_reads
                WHERE announcement=a.id AND revision=a.revision) END readers
            FROM (SELECT * FROM visible_announcements($1) WHERE NOT $2
                UNION ALL SELECT * FROM announcements WHERE $2 AND withdrawn_at IS NULL) a
            LEFT JOIN announcement_reads r ON r.announcement=a.id AND r.revision=a.revision AND r.user_id=$1
            ORDER BY a.published_at DESC,a.id DESC LIMIT 100")
            .bind(user).bind(admin).fetch_all(&self.ordinary).await?)
    }

    pub async fn invitation(&self, digest: &[u8]) -> Result<String> {
        sqlx::query_scalar(
            "SELECT value::text FROM credit_vouchers
            WHERE registration_only AND digest=$1 AND revoked_at IS NULL
            AND redeemed_by IS NULL AND expires_at>clock_timestamp()",
        )
        .bind(digest)
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Denied)
    }
}

#[derive(Clone)]
pub struct PgAnnouncements {
    pub(super) ordinary: PgPool,
}

impl PgAnnouncements {
    pub async fn publish(
        &self,
        write: AuthenticatedWrite,
        announcement: Option<i64>,
        p: Publication,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "publish_announcement", announcement);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            if let Some(rev) = p.revision {
                sqlx::query("UPDATE announcements SET title=$2,body=$3,group_id=$4,expires_at=$5,
                    revision=revision+1,published_at=now() WHERE id=$1 AND revision=$6 AND withdrawn_at IS NULL RETURNING id")
                    .bind(w.id).bind(p.title).bind(p.body).bind(p.group.map(GroupId::get)).bind(p.expires).bind(rev)
                    .fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
            } else {
                sqlx::query("INSERT INTO announcements(id,title,body,group_id,expires_at) VALUES($1,$2,$3,$4,$5)")
                    .bind(w.id).bind(p.title).bind(p.body).bind(p.group.map(GroupId::get)).bind(p.expires).execute(&mut *w.tx).await?;
            }
        }
        w.commit().await
    }

    pub async fn withdraw(
        &self,
        write: AuthenticatedWrite,
        announcement: i64,
        rev: i64,
    ) -> Result<()> {
        let cmd = Command::authenticated(write, "withdraw_announcement", Some(announcement));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE announcements SET withdrawn_at=now() WHERE id=$1 AND revision=$2 AND withdrawn_at IS NULL RETURNING id")
                .bind(w.id).bind(rev).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(())
    }
}

impl PgCommunity {
    pub async fn mark_read(&self, user: i64, id: i64, rev: i64) -> Result<()> {
        let visible: bool = sqlx::query_scalar(
            "WITH target AS (
            SELECT id,revision FROM visible_announcements($1) WHERE id=$2 AND revision=$3
        ), seen AS (
            INSERT INTO announcement_reads(announcement,revision,user_id)
            SELECT id,revision,$1 FROM target ON CONFLICT DO NOTHING
        ) SELECT EXISTS(SELECT FROM target)",
        )
        .bind(user)
        .bind(id)
        .bind(rev)
        .fetch_one(&self.ordinary)
        .await?;
        if !visible {
            return Err(Error::Missing);
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgVoucherAdmin {
    pub(super) ordinary: PgPool,
}

impl PgVoucherAdmin {
    pub async fn issue_voucher(
        &self,
        write: AuthenticatedWrite,
        offer: VoucherOffer<'_>,
    ) -> Result<(i64, bool)> {
        let cmd = Command::authenticated(write, "issue_voucher", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "INSERT INTO credit_vouchers(id,digest,beneficiary,value,expires_at,registration_only,concurrency,group_id,days)
                SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9 WHERE $5>now() AND $4>0 RETURNING id",
            )
            .bind(w.id)
            .bind(offer.digest)
            .bind(offer.beneficiary.map(UserId::get))
            .bind(numeric(&offer.amount))
            .bind(offer.expires)
            .bind(offer.registration_only).bind(offer.concurrency).bind(offer.group_id.map(GroupId::get)).bind(offer.days)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Invalid)?;
        }
        let fresh = w.fresh;
        Ok((w.commit().await?, fresh))
    }

    pub async fn revoke_voucher(&self, write: AuthenticatedWrite, voucher: i64) -> Result<()> {
        let cmd = Command::authenticated(write, "revoke_voucher", Some(voucher));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE credit_vouchers SET revoked_at=now() WHERE id=$1 AND redeemed_by IS NULL
                AND revoked_at IS NULL RETURNING id",
            )
            .bind(w.id)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Conflict)?;
        }
        w.commit().await?;
        Ok(())
    }

    pub async fn edit_vouchers(
        &self,
        write: AuthenticatedWrite,
        keys: Vec<i64>,
        expires: Option<Time>,
    ) -> Result<()> {
        let cmd = Command::authenticated(write, "edit_vouchers", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let n=sqlx::query("WITH selected AS (
                SELECT id FROM credit_vouchers WHERE id=ANY($1) AND redeemed_by IS NULL AND revoked_at IS NULL
                  AND ($2::timestamptz IS NULL OR $2>clock_timestamp()) ORDER BY id FOR UPDATE
              ) UPDATE credit_vouchers SET expires_at=coalesce($2,expires_at),
               revoked_at=CASE WHEN $2 IS NULL THEN now() END WHERE id IN (SELECT id FROM selected)")
                .bind(&keys).bind(expires).execute(&mut *w.tx).await?.rows_affected();
            if n != keys.len() as u64 {
                return Err(Error::Conflict);
            }
            sqlx::query("INSERT INTO audit(actor,action,subject) SELECT $1,'edit_vouchers',unnest($2::bigint[])")
                .bind(w.command.actor).bind(&keys).execute(&mut *w.tx).await?;
        }
        w.commit().await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgRedemptions {
    pub(super) ordinary: PgPool,
}

impl PgRedemptions {
    pub async fn redeem(&self, write: AuthenticatedWrite, digest: &[u8]) -> Result<i64> {
        let cmd = Command::authenticated(write, "redeem_voucher", None);
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            let owner = w.command.actor;
            redeem_credit(&mut w.tx, owner, digest, false).await?;
        }
        w.commit().await
    }
}

pub(super) async fn redeem_credit(
    tx: &mut Tx<'_>,
    owner: i64,
    digest: &[u8],
    registration: bool,
) -> Result<()> {
    let (id,value,concurrency,group,days):(i64,String,Option<i32>,Option<i64>,Option<i32>)=sqlx::query_as(
            "SELECT v.id,v.value::text,v.concurrency,v.group_id,v.days FROM credit_vouchers v
            JOIN users u ON u.id=$2 AND u.enabled
            WHERE v.digest=$1 AND v.registration_only=$3 AND (beneficiary IS NULL OR beneficiary=u.id)
            AND expires_at>clock_timestamp() AND revoked_at IS NULL AND redeemed_by IS NULL
            FOR UPDATE OF v FOR SHARE OF u",
        )
        .bind(digest)
        .bind(owner).bind(registration)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::Denied)?;
    let amount = ::ledger::charge::usd(&value).map_err(|_| Error::Invalid)?;
    let mut settlement = None;
    let mut subscription = None;
    use commerce::fulfillment::Voucher;
    match Voucher::from_terms(concurrency, group, days).ok_or(Error::Invalid)? {
        Voucher::Capacity(delta) => {
            sqlx::query("UPDATE capacity SET ceiling=ceiling+$2 WHERE kind='user' AND resource_id=$1 AND ceiling+$2<=10000 RETURNING resource_id")
                .bind(owner).bind(delta).fetch_optional(&mut **tx).await?.ok_or(Error::Denied)?;
        }
        Voucher::Subscription { group, days } => {
            sqlx::query("SELECT 1 FROM memberships WHERE user_id=$1 AND group_id=$2 FOR SHARE")
                .bind(owner)
                .bind(group)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or(Error::Denied)?;
            subscription = Some(
                entitlements::grant_subscription(
                    tx,
                    id,
                    entitlements::SubscriptionGrant {
                        user: owner.try_into()?,
                        group: group.try_into()?,
                        days,
                        timezone: "UTC".into(),
                        daily: amount,
                        weekly: None,
                        monthly: None,
                    },
                )
                .await?,
            );
        }
        Voucher::Wallet => {
            settlement = Some(ledger::post(tx, owner, "voucher", id, "credit", &amount).await?)
        }
    }
    sqlx::query("UPDATE credit_vouchers SET redeemed_by=$2,settlement_id=$3,subscription_id=$4,redeemed_at=clock_timestamp()
            WHERE id=$1 AND expires_at>clock_timestamp() RETURNING id")
            .bind(id).bind(owner).bind(settlement).bind(subscription).fetch_optional(&mut **tx).await?.ok_or(Error::Denied)?;
    Ok(())
}

pub struct VoucherOffer<'a> {
    pub digest: &'a [u8],
    pub beneficiary: Option<UserId>,
    pub amount: core_types::Amount,
    pub expires: Time,
    pub registration_only: bool,
    pub concurrency: Option<i32>,
    pub group_id: Option<GroupId>,
    pub days: Option<i32>,
}

#[derive(sqlx::FromRow)]
pub struct VoucherRecord {
    pub registration_only: bool,
    pub concurrency: Option<i32>,
    pub group_id: Option<i64>,
    pub days: Option<i32>,
    pub id: i64,
    pub value: String,
    pub beneficiary: Option<i64>,
    pub redeemed_by: Option<i64>,
    pub redeemed_at: Option<Time>,
    pub expires_at: Time,
    pub state: String,
}

impl PgCommunity {
    pub async fn vouchers(
        &self,
        owner: Option<i64>,
        before: Option<i64>,
    ) -> Result<Vec<VoucherRecord>> {
        Ok(sqlx::query_as(
            "SELECT id,registration_only,concurrency,group_id,days,value::text,beneficiary,redeemed_by,redeemed_at,expires_at,
                CASE WHEN redeemed_at IS NOT NULL THEN 'redeemed'
                     WHEN revoked_at IS NOT NULL THEN 'revoked'
                     WHEN expires_at<=now() THEN 'expired' ELSE 'active' END state
            FROM credit_vouchers WHERE ($1::bigint IS NULL OR redeemed_by=$1)
                AND ($2::bigint IS NULL OR id<$2) ORDER BY id DESC LIMIT 51",
        )
        .bind(owner)
        .bind(before)
        .fetch_all(&self.ordinary)
        .await?)
    }

    pub async fn voucher_counts(&self) -> Result<(i64, i64, i64, i64)> {
        Ok(sqlx::query_as("SELECT count(*),count(redeemed_by),count(revoked_at),
            count(*) FILTER(WHERE revoked_at IS NULL AND redeemed_by IS NULL AND expires_at<=now()) FROM credit_vouchers")
            .fetch_one(&self.ordinary).await?)
    }
}
