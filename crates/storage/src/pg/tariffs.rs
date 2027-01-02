use super::*;
use ::ledger::pricing::tariff::{Factors, LocalPeriod, Period, Replacement, Tariff};
use serde::Deserialize;

#[derive(Clone)]
pub struct PgTariffs {
    pub(super) ordinary: PgPool,
}

impl PgTariffs {
    pub async fn tariff(&self, group: core_types::GroupId) -> Result<Tariff> {
        let snapshot: Snapshot = sqlx::query_as(concat!(
            "SELECT tariff.* FROM (SELECT id AS group_id,now() AS at FROM groups WHERE id=$1) tariff_input
             CROSS JOIN LATERAL (", include_str!("tariff_snapshot.sql"), ") tariff"
        )).bind(group.get()).fetch_one(&self.ordinary).await?;
        Ok(snapshot.into_tariff())
    }

    pub async fn time_price(
        &self,
        group: core_types::GroupId,
        at: Option<Time>,
    ) -> Result<(core_types::Amount, bool)> {
        let tariff: Snapshot = sqlx::query_as(concat!(
            "SELECT tariff.* FROM (SELECT $1::bigint AS group_id,coalesce($2,now()) AS at) tariff_input
             CROSS JOIN LATERAL (", include_str!("tariff_snapshot.sql"), ") tariff"
        )).bind(group.get()).bind(at).fetch_one(&self.ordinary).await?;
        Ok((tariff.rounded("1")?, tariff.usage_only))
    }
}

#[derive(sqlx::FromRow)]
pub(super) struct Snapshot {
    pub(super) revision: Option<i64>,
    pub(super) usage_only: bool,
    pub(super) enforce_grant_window: bool,
    pub(super) periods: sqlx::types::Json<Vec<PeriodRow>>,
}

#[derive(Clone, Deserialize)]
pub(super) struct PeriodRow {
    layer: String,
    zone: String,
    factor: String,
    weekdays: bool,
    start_minute: i32,
    end_minute: i32,
    minute: i32,
    day: i32,
}

impl PeriodRow {
    fn into_local(self) -> LocalPeriod {
        LocalPeriod {
            period: Period {
                layer: self.layer,
                zone: self.zone,
                weekdays: self.weekdays,
                start_minute: self.start_minute,
                end_minute: self.end_minute,
                factor: self.factor,
            },
            minute: self.minute,
            day: self.day,
        }
    }
}

impl Snapshot {
    pub(super) fn rounded(&self, membership: &str) -> Result<core_types::Amount> {
        self.factors()?
            .rounded(membership)
            .map_err(|_| Error::Invalid)
    }

    pub(super) fn factors(&self) -> Result<Factors> {
        Factors::at(self.periods.0.iter().cloned().map(PeriodRow::into_local))
            .map_err(|_| Error::Invalid)
    }

    pub(super) fn into_tariff(self) -> Tariff {
        Tariff {
            revision: self.revision,
            usage_only: self.usage_only,
            enforce_grant_window: self.enforce_grant_window,
            periods: self
                .periods
                .0
                .into_iter()
                .map(|row| row.into_local().period)
                .collect(),
        }
    }
}

impl PgPricing {
    pub async fn save_tariff(
        self,
        (write, group, expected_revision, policy): (
            AuthenticatedWrite,
            core_types::GroupId,
            String,
            Replacement,
        ),
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "tariff", Some(group.get()));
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
            if version.to_string() != expected_revision {
                return Err(Error::Stale);
            }
            let (usage_only, enforce_grant_window, periods) = policy.into_parts();
            sqlx::query("INSERT INTO tariffs(group_id,revision,usage_only,enforce_grant_window) VALUES($1,$2,$3,$4)").bind(group.get()).bind(version+1).bind(usage_only)
               .bind(enforce_grant_window).execute(&mut *w.tx).await?;
            for p in periods {
                let factor = p.publication_factor().map_err(|_| Error::Invalid)?;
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
