use super::*;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, Deserialize, ToSchema, sqlx::FromRow)]
#[serde(deny_unknown_fields)]
pub struct Period {
    layer: String,
    zone: String,
    weekdays: bool,
    start_minute: i32,
    end_minute: i32,
    factor: String,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Tariff {
    pub revision: String,
    usage_only: bool,
    enforce_grant_window: bool,
    periods: Vec<Period>,
}
impl Tariff {
    fn validate(&self) -> Result<()> {
        if self.periods.len() > 48 || (!self.usage_only && !self.enforce_grant_window) {
            return Err(Error::Invalid);
        }
        let mut occupied = std::collections::HashSet::new();
        let mut zones = std::collections::HashMap::new();
        for p in &self.periods {
            if !(0..1440).contains(&p.start_minute)
                || !(0..=1440).contains(&p.end_minute)
                || p.start_minute == p.end_minute
                || !matches!(p.layer.as_str(), "group" | "channel")
                || p.zone.is_empty()
                || p.zone == "Local"
                || zones
                    .insert(&p.layer, &p.zone)
                    .is_some_and(|prev| prev != &p.zone)
            {
                return Err(Error::Invalid);
            }
            let end = if p.end_minute < p.start_minute {
                1440 + p.end_minute
            } else {
                p.end_minute
            };
            for minute in p.start_minute..end {
                if !occupied.insert((&p.layer, minute % 1440)) {
                    return Err(Error::Invalid);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgTariffs {
    pub(super) ordinary: PgPool,
}

impl PgTariffs {
    pub async fn tariff(&self, group: core_types::GroupId) -> Result<Tariff> {
        let (revision,usage_only,enforce_grant_window):(Option<i64>,bool,bool)=sqlx::query_as(
          "SELECT t.revision,t.usage_only,t.enforce_grant_window FROM groups g CROSS JOIN tariff_at($1,now()) t WHERE g.id=$1")
          .bind(group.get()).fetch_one(&self.ordinary).await?;
        let periods = sqlx::query_as(
            "SELECT layer,zone,weekdays,start_minute,end_minute,factor::text FROM tariff_periods
          WHERE group_id=$1 AND revision=$2 ORDER BY layer,start_minute",
        )
        .bind(group.get())
        .bind(revision)
        .fetch_all(&self.ordinary)
        .await?;
        Ok(Tariff {
            revision: revision.unwrap_or_default().to_string(),
            usage_only,
            enforce_grant_window,
            periods,
        })
    }

    pub async fn time_price(
        &self,
        group: core_types::GroupId,
        at: Option<Time>,
    ) -> Result<(String, bool)> {
        let tariff: Snapshot = sqlx::query_as(concat!(
            "SELECT tariff.* FROM (SELECT $1::bigint AS group_id,coalesce($2,now()) AS at) tariff_input
             CROSS JOIN LATERAL (", include_str!("tariff_snapshot.sql"), ") tariff"
        )).bind(group.get()).bind(at).fetch_one(&self.ordinary).await?;
        Ok((tariff.factor("1")?, tariff.usage_only))
    }
}

#[derive(sqlx::FromRow)]
pub(super) struct Snapshot {
    pub(super) revision: Option<i64>,
    pub(super) usage_only: bool,
    pub(super) enforce_grant_window: bool,
    periods: sqlx::types::Json<Vec<LocalPeriod>>,
}

#[derive(Deserialize)]
struct LocalPeriod {
    layer: String,
    factor: String,
    weekdays: bool,
    start: i32,
    end: i32,
    minute: i32,
    day: i32,
}

impl Snapshot {
    pub(super) fn factor(&self, membership: &str) -> Result<String> {
        let mut layers = std::collections::BTreeMap::new();
        for row in &self.periods.0 {
            if ::ledger::pricing::tariff_period_applies(
                row.start,
                row.end,
                row.weekdays,
                row.minute,
                row.day,
            ) && layers
                .insert(
                    &row.layer,
                    ::ledger::charge::usd(&row.factor).map_err(|_| Error::Invalid)?,
                )
                .is_some()
            {
                return Err(Error::Invalid);
            }
        }
        let membership = ::ledger::charge::usd(membership).map_err(|_| Error::Invalid)?;
        let factors = layers.into_values().collect::<Vec<_>>();
        let factor =
            ::ledger::charge::scaled(&membership, 1, 1, &factors).map_err(|_| Error::Invalid)?;
        Ok(factor.to_string())
    }
}

impl PgPricing {
    pub async fn save_tariff(
        &self,
        write: AuthenticatedWrite,
        group: core_types::GroupId,
        policy: Tariff,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "tariff", Some(group.get()));
        policy.validate()?;
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT 1 FROM groups WHERE id=$1 FOR UPDATE")
                .bind(group.get())
                .fetch_one(&mut *w.tx)
                .await?;
            let version: i64 = sqlx::query_scalar(
                "SELECT coalesce(max(revision),0) FROM tariffs WHERE group_id=$1",
            )
            .bind(group.get())
            .fetch_one(&mut *w.tx)
            .await?;
            if version.to_string() != policy.revision {
                return Err(Error::Stale);
            }
            sqlx::query("INSERT INTO tariffs(group_id,revision,usage_only,enforce_grant_window) VALUES($1,$2,$3,$4)").bind(group.get()).bind(version+1).bind(policy.usage_only)
               .bind(policy.enforce_grant_window).execute(&mut *w.tx).await?;
            for p in policy.periods {
                let factor = ::ledger::charge::usd(&p.factor).map_err(|_| Error::Invalid)?;
                sqlx::query(
                    "INSERT INTO tariff_periods SELECT $1,$2,$3,$4,$5,$6,$7,$8 WHERE EXISTS
                 (SELECT FROM pg_timezone_names WHERE name=$4) RETURNING 1",
                )
                .bind(group.get())
                .bind(version + 1)
                .bind(p.layer)
                .bind(p.zone)
                .bind(p.weekdays)
                .bind(p.start_minute)
                .bind(p.end_minute)
                .bind(numeric(&factor))
                .fetch_optional(&mut *w.tx)
                .await?
                .ok_or(Error::Invalid)?;
            }
            // Tariffs have their own revision. Changing the routing revision
            // here would invalidate an in-flight retry with a frozen quote.
        }
        w.commit().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn midnight_overlap_is_per_layer() {
        let period = |layer: &str, start, end| Period {
            layer: layer.into(),
            zone: "Asia/Shanghai".into(),
            weekdays: true,
            start_minute: start,
            end_minute: end,
            factor: "2".into(),
        };
        let mut tariff = Tariff {
            revision: "0".into(),
            usage_only: false,
            enforce_grant_window: true,
            periods: vec![
                period("channel", 1300, 50),
                period("channel", 50, 65),
                period("group", 0, 60),
            ],
        };
        assert!(tariff.validate().is_ok());
        tariff.periods.push(period("channel", 49, 50));
        assert!(tariff.validate().is_err());
    }
}
