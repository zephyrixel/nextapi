use super::*;
use application::write::Failure;
use gateway::usage::{Attempt, Call, Diagnostic, Filter, GrantUsage, Review};

projection!(GrantUsageRow => GrantUsage {
    rates: Vec<gateway::usage::GrantRate>, price_factor: String, rpm: i32, grant_id: i64,
    as_of: Time, since: Time, calls: i64, amount: String,
    limits: Vec<gateway::usage::GrantLimit>,
});

#[derive(Clone)]
pub struct PgUsage {
    pub(super) ordinary: PgPool,
}

projection!(CallRow => Call {
    id: i64, model: String,
    #[sqlx(rename = "dimension", try_from = "String")]
    meter: ::ledger::MeterSpec,
    state: String, amount: Option<String>, units: Option<i64>, input_units: Option<i64>,
    cached_input: Option<i64>, service_tier: Option<String>, bound: bool, ended: bool,
    created_at: Time,
});
projection!(AttemptRow => Attempt {
    id: i64, account_id: i64, ordinal: i64, acceptance: String, cause: Option<String>,
    cost: Option<String>, duration_ms: Option<i64>, first_output_ms: Option<i64>,
});
projection!(ReviewRow => Review {
    call_id: i64, reason: String, created_at: Time, resolved: bool,
    confirmed_units: Option<i64>, confirmed_input: Option<i64>,
    confirmed_cached_input: Option<i64>, confirmed_tier: Option<String>,
    requires_input: bool,
});

impl application::usage::Read for PgUsage {
    async fn usage(
        &self,
        user: i64,
        id: Option<i64>,
        f: Filter,
    ) -> std::result::Result<Vec<Call>, Failure> {
        Ok(sqlx::query_as::<_, CallRow>("SELECT * FROM metered_calls
            WHERE user_id=$1 AND ($2::bigint IS NULL OR id=$2)
            AND ($3::timestamptz IS NULL OR created_at>=$3) AND ($4::timestamptz IS NULL OR created_at<$4)
            AND ($5::bigint IS NULL OR group_id=$5) AND ($6::text IS NULL OR model=$6)
            AND ($7::text IS NULL OR state=$7) AND ($8::timestamptz IS NULL OR (created_at,id)<($8,$9))
            ORDER BY created_at DESC,id DESC LIMIT $10")
            .bind(user).bind(id).bind(f.from).bind(f.until).bind(f.group).bind(f.model).bind(f.state)
            .bind(f.before.map(|v|v.0)).bind(f.before.map(|v|v.1)).bind(f.limit)
            .fetch_all(&self.ordinary).await.map(project_rows).map_err(Error::from)?)
    }
    async fn reviews(
        &self,
        actor: &access::Actor,
        f: Filter,
    ) -> std::result::Result<Vec<Review>, Failure> {
        Ok(sqlx::query_as::<_, ReviewRow>(
            "SELECT r.* FROM review_details r JOIN calls c ON c.id=r.call_id
            WHERE NOT r.resolved AND review_in_scope($1,$2,r.call_id)
              AND ($3::timestamptz IS NULL OR r.created_at>=$3) AND r.created_at<$4
              AND ($5::bigint IS NULL OR c.group_id=$5) AND ($6::text IS NULL OR c.model=$6)
              AND ($7::text IS NULL OR $7='open')
              AND ($8::timestamptz IS NULL OR (r.created_at,r.call_id)<($8,$9))
            ORDER BY r.created_at DESC,r.call_id DESC LIMIT $10",
        )
        .bind(actor.id)
        .bind(actor.revision)
        .bind(f.from)
        .bind(f.until)
        .bind(f.group)
        .bind(f.model)
        .bind(f.state)
        .bind(f.before.map(|p| p.0))
        .bind(f.before.map(|p| p.1))
        .bind(f.limit)
        .fetch_all(&self.ordinary)
        .await
        .map(project_rows)
        .map_err(Error::from)?)
    }
    async fn diagnostic(
        &self,
        actor: &access::Actor,
        id: i64,
    ) -> std::result::Result<Diagnostic, Failure> {
        let mut tx = super::connections::read_snapshot(&self.ordinary).await?;
        let call = sqlx::query_as::<_, CallRow>(
            "SELECT * FROM metered_calls WHERE id=$1 AND review_in_scope($2,$3,id)",
        )
        .bind(id)
        .bind(actor.id)
        .bind(actor.revision)
        .fetch_one(&mut *tx)
        .await
        .map_err(Error::from)?
        .into();
        let (route, excluded) = sqlx::query_as("SELECT route_id,excluded FROM quotes WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(Error::from)?;
        let attempts = sqlx::query_as::<_, AttemptRow>(
            "SELECT id,account_id,ordinal,acceptance,cause,cost::text,
            (extract(epoch FROM (first_output_at-started_at))*1000)::bigint first_output_ms,
            (extract(epoch FROM (finished_at-started_at))*1000)::bigint duration_ms
            FROM attempts WHERE call_id=$1 ORDER BY ordinal",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await
        .map(project_rows)
        .map_err(Error::from)?;
        let review =
            sqlx::query_as::<_, ReviewRow>("SELECT * FROM review_details WHERE call_id=$1")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(Error::from)?
                .map(Into::into);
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
        #[derive(sqlx::FromRow)]
        struct Snapshot {
            channel_supported: bool,
            #[sqlx(flatten)]
            tariff: tariffs::Snapshot,
            #[sqlx(flatten)]
            usage: GrantUsageRow,
        }
        let Snapshot { channel_supported, tariff, usage } = sqlx::query_as(concat!(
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
        grants::check_channel(channel_supported)?;
        let exact_factor = tariff.factors()?.exact("1").map_err(|_| Error::Invalid)?;
        Ok((usage.into(), tariff.into_tariff(), exact_factor))
    }
}
