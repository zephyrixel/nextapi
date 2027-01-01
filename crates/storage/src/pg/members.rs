use super::*;
use core_types::{GroupId, UserId};

#[derive(Clone)]
pub struct PgMembers {
    pub(super) ordinary: PgPool,
}

#[derive(sqlx::FromRow)]
struct PublicPriceRow {
    pub group_id: i64,
    pub platform: String,
    pub model: String,
    pub dimension: String,
    pub price: String,
    pub denominator: String,
    pub output: Option<String>,
    pub cached: Option<String>,
}
use application::site::PublicPrice;

impl PgMembers {
    pub async fn public_prices(&self, groups: &[GroupId]) -> Result<Vec<PublicPrice>> {
        let groups = groups.iter().map(|group| group.get()).collect::<Vec<_>>();
        let rows: Vec<PublicPriceRow> = sqlx::query_as("SELECT DISTINCT p.group_id,coalesce(r.adapter,c.platform) platform,p.model,p.dimension,p.unit_price::text price,p.denominator::text denominator,
            p.output_unit_price::text output,p.cached_input_unit_price::text cached FROM prices p JOIN channels c ON c.group_id=p.group_id
            JOIN routes r ON r.group_id=p.group_id AND r.model=p.model
            WHERE p.group_id=ANY($1) AND p.starts_at<=now() AND p.ends_at>now() ORDER BY platform,p.model,p.dimension LIMIT 500")
            .bind(groups).fetch_all(&self.ordinary).await?;
        rows.into_iter()
            .map(|row| {
                Ok(PublicPrice {
                    group_id: row.group_id.try_into()?,
                    platform: row.platform,
                    model: row.model,
                    dimension: row.dimension,
                    price: row.price,
                    denominator: row.denominator,
                    output: row.output,
                    cached: row.cached,
                })
            })
            .collect()
    }
    pub async fn is_admin(&self, user: UserId) -> Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT admin AND enabled FROM users WHERE id=$1")
                .bind(user.get())
                .fetch_one(&self.ordinary)
                .await?,
        )
    }
}

impl PgMembers {
    pub async fn login_consent(&self, user: i64, revision: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO login_consents(user_id,revision) VALUES($1,$2) ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(revision)
        .execute(&self.ordinary)
        .await?;
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct ChannelRow {
    group_id: i64,
    name: String,
    platform: String,
    models: Vec<String>,
}

impl application::members::MemberChannels for PgMembers {
    async fn member_channels(
        &self,
        user: UserId,
    ) -> std::result::Result<Vec<application::members::MemberChannel>, application::write::Failure>
    {
        let rows: Vec<ChannelRow> = sqlx::query_as(
            "SELECT g.id group_id,g.name,c.platform,
                ARRAY(SELECT model FROM routes WHERE group_id=g.id ORDER BY model) models
             FROM memberships m JOIN groups g ON g.id=m.group_id JOIN channels c ON c.group_id=g.id
             WHERE m.user_id=$1 ORDER BY g.sort_order,g.id",
        )
        .bind(user.get())
        .fetch_all(&self.ordinary)
        .await
        .map_err(Error::from)?;
        rows.into_iter()
            .map(|row| {
                Ok(application::members::MemberChannel {
                    group_id: row.group_id.try_into().map_err(Error::from)?,
                    name: row.name,
                    platform: row.platform,
                    models: row.models,
                })
            })
            .collect()
    }
}
