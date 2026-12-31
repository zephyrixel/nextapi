use super::*;

pub struct Offer {
    pub label: String,
    pub domain: Option<String>,
    pub reward: core_types::Amount,
    pub starts_at: Time,
    pub ends_at: Time,
    pub use_limit: i32,
}

#[derive(sqlx::FromRow)]
pub struct Campaign {
    pub id: i64,
    pub revision: i64,
    pub label: String,
    pub domain: Option<String>,
    pub reward: String,
    pub starts_at: Time,
    pub ends_at: Time,
    pub use_limit: i32,
    pub used: i32,
    pub state: String,
}

#[derive(sqlx::FromRow)]
pub struct Award {
    pub id: i64,
    pub user_id: i64,
    pub revision: i64,
    pub settlement_id: i64,
    pub reward: String,
    pub used_at: Time,
}

#[derive(Clone)]
pub struct PgPromotions {
    pub(super) ordinary: PgPool,
}

impl PgPromotions {
    pub async fn save_promotion(
        &self,
        cmd: Command,
        offer: Offer,
        expected: Option<i64>,
        digest: &[u8],
    ) -> Result<(i64, bool)> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let sql = if expected.is_some() {
                "UPDATE promotions SET label=$2,domain=$3,reward=$4,starts_at=$5,ends_at=$6,use_limit=$7,revision=revision+1
                 WHERE id=$1 AND revision=$8 AND retired_at IS NULL AND used<=$7 AND $6>clock_timestamp() RETURNING id"
            } else {
                "INSERT INTO promotions(id,label,domain,reward,starts_at,ends_at,use_limit,digest)
                 SELECT $1,$2,$3,$4,$5,$6,$7,$8 WHERE $6>clock_timestamp() RETURNING id"
            };
            let q = sqlx::query_scalar::<_, i64>(sql)
                .bind(w.id)
                .bind(offer.label)
                .bind(offer.domain)
                .bind(numeric(&offer.reward))
                .bind(offer.starts_at)
                .bind(offer.ends_at)
                .bind(offer.use_limit);
            let q = match expected {
                Some(rev) => q.bind(rev),
                None => q.bind(digest),
            };
            q.fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
        }
        let fresh = w.fresh;
        Ok((w.commit().await?, fresh))
    }

    pub async fn retire_promotion(&self, cmd: Command, expected: i64) -> Result<()> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE promotions SET retired_at=clock_timestamp(),revision=revision+1
              WHERE id=$1 AND revision=$2 AND retired_at IS NULL RETURNING id",
            )
            .bind(w.id)
            .bind(expected)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(())
    }
}

impl PgPromotions {
    pub async fn promotions(
        &self,
        target: Option<i64>,
        before: Option<i64>,
    ) -> Result<Vec<Campaign>> {
        Ok(sqlx::query_as("SELECT id,revision,label,domain,reward::text,starts_at,ends_at,use_limit,used,
            CASE WHEN retired_at IS NOT NULL THEN 'retired' WHEN now()>=ends_at THEN 'expired'
             WHEN used>=use_limit THEN 'exhausted' WHEN now()<starts_at THEN 'scheduled' ELSE 'active' END state
            FROM promotions WHERE ($1::bigint IS NULL OR id=$1) AND ($2::bigint IS NULL OR id<$2)
            ORDER BY id DESC LIMIT 51").bind(target).bind(before).fetch_all(&self.ordinary).await?)
    }

    pub async fn awards(&self, target: i64, before: Option<i64>) -> Result<Vec<Award>> {
        Ok(sqlx::query_as(
            "SELECT u.id,user_id,revision,settlement_id,s.amount::text reward,used_at
            FROM promotion_uses u JOIN settlements s ON s.id=u.settlement_id
            WHERE promotion_id=$1 AND ($2::bigint IS NULL OR u.id<$2) ORDER BY u.id DESC LIMIT 51",
        )
        .bind(target)
        .bind(before)
        .fetch_all(&self.ordinary)
        .await?)
    }

    pub async fn promotion_reward(&self, domain: &str, digest: &[u8]) -> Result<String> {
        sqlx::query_scalar("SELECT reward::text FROM available_promotions WHERE digest=$1 AND (domain IS NULL OR domain=$2)")
            .bind(digest).bind(domain).fetch_optional(&self.ordinary).await?.ok_or(Error::Denied)
    }

    pub async fn domain_users(&self, domain: &str) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE split_part(verified_email,'@',2)=$1",
        )
        .bind(domain)
        .fetch_one(&self.ordinary)
        .await?)
    }

    pub(super) async fn award_promotion(
        tx: &mut Tx<'_>,
        user: i64,
        domain: &str,
        digest: &[u8],
    ) -> Result<()> {
        // PostgreSQL rechecks the predicate after a concurrent final redemption.
        let (promotion,revision,award,value):(i64,i64,i64,String)=sqlx::query_as(
           "UPDATE available_promotions SET used=used+1 WHERE digest=$1 AND (domain IS NULL OR domain=$2) RETURNING id,revision,nextval('entity_id'),reward::text")
          .bind(digest).bind(domain).fetch_optional(&mut **tx).await?.ok_or(Error::Denied)?;
        let amount = ::ledger::charge::usd(&value).map_err(|_| Error::Invalid)?;
        let settlement = ledger::post(tx, user, "promotion", award, "credit", &amount).await?;
        sqlx::query("INSERT INTO promotion_uses(id,promotion_id,revision,user_id,settlement_id) VALUES($1,$2,$3,$4,$5)")
          .bind(award).bind(promotion).bind(revision).bind(user).bind(settlement).execute(&mut **tx).await?;
        Ok(())
    }
}
