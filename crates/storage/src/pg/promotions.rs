use super::*;
use application::{promotions::Promotions, write::Failure};
use commerce::promotion::{self, Award, Campaign, Offer, State};

#[derive(sqlx::FromRow)]
struct CampaignRow {
    pub id: i64,
    pub revision: i64,
    pub label: String,
    pub domain: Option<String>,
    pub reward: String,
    pub starts_at: Time,
    pub ends_at: Time,
    pub use_limit: i32,
    pub used: i32,
    retired: bool,
    observed_at: Time,
}

impl CampaignRow {
    fn status(&self, observed_at: Time) -> State {
        State::at(
            observed_at,
            self.starts_at,
            self.ends_at,
            self.retired,
            self.used,
            self.use_limit,
        )
    }
}

const CAMPAIGN: &str = "id,revision,label,domain,reward::text,starts_at,ends_at,use_limit,used,
    retired_at IS NOT NULL retired";

#[derive(Clone)]
pub struct PgPromotions {
    pub(super) ordinary: PgPool,
}

impl Promotions for PgPromotions {
    async fn save_promotion(
        &self,
        write: AuthenticatedWrite,
        offer: Offer,
        existing: Option<(i64, i64)>,
        digest: &[u8],
    ) -> std::result::Result<(i64, bool), Failure> {
        let cmd = match existing {
            Some((promotion, _)) => {
                Command::authenticated(write, "edit_promotion", Some(promotion))
            }
            None => Command::authenticated(write, "create_promotion", None),
        };
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            if !promotion::valid_terms(
                offer.starts_at,
                offer.ends_at,
                offer.use_limit,
                &offer.reward,
            ) {
                return Err(Failure::Invalid);
            }
            let sql = if existing.is_some() {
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
            let q = match existing {
                Some((_, rev)) => q.bind(rev),
                None => q.bind(digest),
            };
            q.fetch_optional(&mut *w.tx)
                .await
                .map_err(Error::from)?
                .ok_or(Error::Stale)?;
        }
        let fresh = w.fresh;
        Ok((w.commit().await?, fresh))
    }

    async fn retire_promotion(
        &self,
        write: AuthenticatedWrite,
        promotion: i64,
        expected: i64,
    ) -> std::result::Result<(), Failure> {
        let cmd = Command::authenticated(write, "retire_promotion", Some(promotion));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE promotions SET retired_at=clock_timestamp(),revision=revision+1
              WHERE id=$1 AND revision=$2 AND retired_at IS NULL RETURNING id",
            )
            .bind(w.id)
            .bind(expected)
            .fetch_optional(&mut *w.tx)
            .await
            .map_err(Error::from)?
            .ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(())
    }

    async fn promotions(
        &self,
        target: Option<i64>,
        before: Option<i64>,
    ) -> std::result::Result<Vec<Campaign>, Failure> {
        let campaigns: Vec<CampaignRow> = sqlx::query_as(&format!(
            "SELECT {CAMPAIGN}, now() observed_at FROM promotions
             WHERE ($1::bigint IS NULL OR id=$1) AND ($2::bigint IS NULL OR id<$2)
             ORDER BY id DESC LIMIT 51"
        ))
        .bind(target)
        .bind(before)
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?;
        Ok(campaigns
            .into_iter()
            .map(|row| {
                let state = row.status(row.observed_at);
                Campaign {
                    id: row.id,
                    revision: row.revision,
                    label: row.label,
                    domain: row.domain,
                    reward: row.reward,
                    starts_at: row.starts_at,
                    ends_at: row.ends_at,
                    use_limit: row.use_limit,
                    used: row.used,
                    state,
                }
            })
            .collect())
    }

    async fn awards(
        &self,
        target: i64,
        before: Option<i64>,
    ) -> std::result::Result<Vec<Award>, Failure> {
        let rows = sqlx::query_as(
            "SELECT u.id,user_id,revision,settlement_id,s.amount::text reward,used_at
            FROM promotion_uses u JOIN settlements s ON s.id=u.settlement_id
            WHERE promotion_id=$1 AND ($2::bigint IS NULL OR u.id<$2) ORDER BY u.id DESC LIMIT 51",
        )
        .bind(target)
        .bind(before)
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(
                |(id, user_id, revision, settlement_id, reward, used_at)| Award {
                    id,
                    user_id,
                    revision,
                    settlement_id,
                    reward,
                    used_at,
                },
            )
            .collect())
    }
}

impl PgPromotions {
    pub async fn promotion_reward(&self, domain: &str, digest: &[u8]) -> Result<String> {
        let campaign: CampaignRow = sqlx::query_as(&format!(
            "SELECT {CAMPAIGN}, clock_timestamp() observed_at FROM promotions WHERE digest=$1"
        ))
        .bind(digest)
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Denied)?;
        if !campaign
            .status(campaign.observed_at)
            .eligible(campaign.domain.as_deref(), domain)
        {
            return Err(Error::Denied);
        }
        Ok(campaign.reward)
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
        let campaign: CampaignRow = sqlx::query_as(&format!(
            "SELECT {CAMPAIGN}, now() observed_at FROM promotions WHERE digest=$1 FOR UPDATE"
        ))
        .bind(digest)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::Denied)?;
        // Check the closing time and remaining uses after waiting for the campaign lock.
        let now: Time = sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&mut **tx)
            .await?;
        if !campaign
            .status(now)
            .eligible(campaign.domain.as_deref(), domain)
        {
            return Err(Error::Denied);
        }
        let award: i64 = sqlx::query_scalar(
            "UPDATE promotions SET used=used+1 WHERE id=$1 RETURNING nextval('entity_id')",
        )
        .bind(campaign.id)
        .fetch_one(&mut **tx)
        .await?;
        let amount = ::ledger::charge::usd(&campaign.reward).map_err(|_| Error::Invalid)?;
        let settlement = ledger::post(tx, user, "promotion", award, "credit", &amount).await?;
        sqlx::query("INSERT INTO promotion_uses(id,promotion_id,revision,user_id,settlement_id) VALUES($1,$2,$3,$4,$5)")
          .bind(award).bind(campaign.id).bind(campaign.revision).bind(user).bind(settlement).execute(&mut **tx).await?;
        Ok(())
    }
}
