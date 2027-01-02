use super::*;
use application::write::Failure;
use gateway::usage::{Attempt, Call, Diagnostic, Filter, GrantUsage, Review};
use sqlx::{Row as _, postgres::PgRow};

#[derive(Clone)]
pub struct PgUsage {
    pub(super) ordinary: PgPool,
}
fn read_call(row: PgRow) -> sqlx::Result<Call> {
    Ok(Call {
        id: row.try_get("id")?,
        model: row.try_get("model")?,
        meter: ::ledger::MeterSpec::named(row.try_get("dimension")?).ok_or_else(|| {
            sqlx::Error::ColumnDecode {
                index: "dimension".into(),
                source: "unknown meter".into(),
            }
        })?,
        state: row.try_get("state")?,
        amount: row.try_get("amount")?,
        units: row.try_get("units")?,
        input_units: row.try_get("input_units")?,
        cached_input: row.try_get("cached_input")?,
        service_tier: row.try_get("service_tier")?,
        bound: row.try_get("bound")?,
        ended: row.try_get("ended")?,
        created_at: row.try_get("created_at")?,
    })
}
fn read_attempt(row: PgRow) -> sqlx::Result<Attempt> {
    Ok(Attempt {
        id: row.try_get("id")?,
        account_id: row.try_get("account_id")?,
        ordinal: row.try_get("ordinal")?,
        acceptance: row.try_get("acceptance")?,
        cause: row.try_get("cause")?,
        cost: row.try_get("cost")?,
        duration_ms: row.try_get("duration_ms")?,
        first_output_ms: row.try_get("first_output_ms")?,
    })
}
fn read_review(row: PgRow) -> sqlx::Result<Review> {
    Ok(Review {
        call_id: row.try_get("call_id")?,
        reason: row.try_get("reason")?,
        created_at: row.try_get("created_at")?,
        resolved: row.try_get("resolved")?,
        confirmed_units: row.try_get("confirmed_units")?,
        confirmed_input: row.try_get("confirmed_input")?,
        confirmed_cached_input: row.try_get("confirmed_cached_input")?,
        confirmed_tier: row.try_get("confirmed_tier")?,
        requires_input: row.try_get("requires_input")?,
    })
}

impl application::usage::Read for PgUsage {
    async fn usage(
        &self,
        user: i64,
        id: Option<i64>,
        f: Filter,
    ) -> std::result::Result<Vec<Call>, Failure> {
        Ok(sqlx::query("SELECT * FROM metered_calls
            WHERE user_id=$1 AND ($2::bigint IS NULL OR id=$2)
            AND ($3::timestamptz IS NULL OR created_at>=$3) AND ($4::timestamptz IS NULL OR created_at<$4)
            AND ($5::bigint IS NULL OR group_id=$5) AND ($6::text IS NULL OR model=$6)
            AND ($7::text IS NULL OR state=$7) AND ($8::timestamptz IS NULL OR (created_at,id)<($8,$9))
            ORDER BY created_at DESC,id DESC LIMIT $10")
            .bind(user).bind(id).bind(f.from).bind(f.until).bind(f.group).bind(f.model).bind(f.state)
            .bind(f.before.map(|v|v.0)).bind(f.before.map(|v|v.1)).bind(f.limit)
            .try_map(read_call)
            .fetch_all(&self.ordinary).await.map_err(Error::from)?)
    }
    async fn reviews(&self, actor: &access::Actor) -> std::result::Result<Vec<Review>, Failure> {
        Ok(sqlx::query("SELECT * FROM review_details
            WHERE NOT resolved AND review_in_scope($1,$2,call_id) ORDER BY created_at DESC,call_id DESC")
            .bind(actor.id).bind(actor.revision)
            .try_map(read_review)
            .fetch_all(&self.ordinary).await.map_err(Error::from)?)
    }
    async fn diagnostic(
        &self,
        actor: &access::Actor,
        id: i64,
    ) -> std::result::Result<Diagnostic, Failure> {
        let mut tx = super::connections::read_snapshot(&self.ordinary).await?;
        let call =
            sqlx::query("SELECT * FROM metered_calls WHERE id=$1 AND review_in_scope($2,$3,id)")
                .bind(id)
                .bind(actor.id)
                .bind(actor.revision)
                .try_map(read_call)
                .fetch_one(&mut *tx)
                .await
                .map_err(Error::from)?;
        let (route, excluded) = sqlx::query_as("SELECT route_id,excluded FROM quotes WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(Error::from)?;
        let attempts = sqlx::query(
            "SELECT id,account_id,ordinal,acceptance,cause,cost::text,
            (extract(epoch FROM (first_output_at-started_at))*1000)::bigint first_output_ms,
            (extract(epoch FROM (finished_at-started_at))*1000)::bigint duration_ms
            FROM attempts WHERE call_id=$1 ORDER BY ordinal",
        )
        .bind(id)
        .try_map(read_attempt)
        .fetch_all(&mut *tx)
        .await
        .map_err(Error::from)?;
        let review = sqlx::query("SELECT * FROM review_details WHERE call_id=$1")
            .bind(id)
            .try_map(read_review)
            .fetch_optional(&mut *tx)
            .await
            .map_err(Error::from)?;
        tx.commit().await.map_err(Error::from)?;
        Ok(Diagnostic {
            call,
            attempts,
            route,
            excluded,
            review,
        })
    }
}

impl PgUsage {
    /// One snapshot for eligibility, today's settled charges and current
    /// limits. Never include a shared wallet, platform or account balance.
    pub async fn grant_usage(
        &self,
        digest: &[u8],
        source: std::net::IpAddr,
        dedicated: bool,
    ) -> Result<(GrantUsage, ::ledger::pricing::tariff::Tariff, String)> {
        let scope = access::keys::Subject::Presented { dedicated }.scope(source);
        let row = sqlx::query(concat!(
            "WITH auth AS (SELECT * FROM active_grant($1,$2::text::inet,$3)), rules AS (
                SELECT h.*, make_interval(hours=>p.hours) AS span
                FROM hard_limits h JOIN auth g ON h.scope_kind='invocation' AND h.scope_id=g.id
                JOIN unnest($4::text[], $5::integer[]) p(dimension,hours) ON p.dimension=h.dimension
            ), limits AS (
                SELECT w.dimension,w.ceiling,w.used,w.held,w.ends_at
                FROM quota_windows w JOIN auth g ON w.id=g.window_id
                WHERE w.scope_kind='invocation' AND w.scope_id=g.id
                UNION ALL
                SELECT r.dimension,r.ceiling,coalesce(w.used,0),coalesce(w.held,0),
                    date_bin(r.span,now(),r.anchor)+r.span
                FROM rules r LEFT JOIN quota_windows w
                  ON (w.scope_kind,w.scope_id,w.dimension,w.generation,w.starts_at)=
                     (r.scope_kind,r.scope_id,r.dimension,r.id,date_bin(r.span,now(),r.anchor))
            )
            SELECT ARRAY(SELECT ROW(p.model,p.dimension,p.unit_price::text,p.denominator::bigint,
                    p.output_unit_price::text,p.cached_input_unit_price::text,p.basis)
                  FROM prices p WHERE p.group_id=g.group_id AND p.starts_at<=now() AND p.ends_at>now()
                  ORDER BY p.model,p.dimension) rates,
                t.*,
                g.channel_supported,g.id AS grant_id,now() AS as_of,date_trunc('day',now(),'UTC') AS since,
                totals.calls,totals.amount,coalesce(m.price_factor,1)::text price_factor,coalesce(m.rpm_override,m.rpm) rpm,
                ARRAY(SELECT ROW(dimension,ceiling::text,used::text,held::text,
                    greatest(0,ceiling-used-held)::text,ends_at) FROM limits ORDER BY dimension) AS limits
            FROM auth g JOIN memberships m ON m.user_id=g.user_id AND m.group_id=g.group_id CROSS JOIN LATERAL (
                SELECT count(*) AS calls,coalesce(sum(amount),0)::text AS amount
                FROM report_calls WHERE grant_id=g.id AND state='settled'
                  AND created_at>=date_trunc('day',now(),'UTC') AND created_at<=now()
            ) totals
            CROSS JOIN LATERAL (SELECT g.group_id,now() AS at) tariff_input
            CROSS JOIN LATERAL (", include_str!("tariff_snapshot.sql"), ") t"
        ))
        .bind(digest)
        .bind(scope.address.to_string())
        .bind(pool::routes::required_channel(scope.dedicated))
        .bind(&::ledger::HARD_PERIODS.map(|(name, _)| name)[..])
        .bind(&::ledger::HARD_PERIODS.map(|(_, hours)| hours)[..])
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Authentication)?;
        grants::check_channel(row.try_get("channel_supported")?)?;
        let tariff: tariffs::Snapshot = sqlx::FromRow::from_row(&row)?;
        let exact_factor = tariff.factors()?.exact("1").map_err(|_| Error::Invalid)?;
        Ok((
            GrantUsage {
                rates: row.try_get("rates")?,
                price_factor: row.try_get("price_factor")?,
                rpm: row.try_get("rpm")?,
                grant_id: row.try_get("grant_id")?,
                as_of: row.try_get("as_of")?,
                since: row.try_get("since")?,
                calls: row.try_get("calls")?,
                amount: row.try_get("amount")?,
                limits: row.try_get("limits")?,
            },
            tariff.into_tariff(),
            exact_factor,
        ))
    }
}
