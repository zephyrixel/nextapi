use super::*;

#[derive(Clone)]
pub struct PgUsage {
    pub(super) ordinary: PgPool,
}
#[derive(sqlx::FromRow)]
pub struct Call {
    pub id: i64,
    pub model: String,
    #[sqlx(rename = "dimension", try_from = "String")]
    pub meter: ::ledger::MeterSpec,
    pub state: String,
    pub amount: Option<String>,
    pub units: Option<i64>,
    pub input_units: Option<i64>,
    pub cached_input: Option<i64>,
    pub service_tier: Option<String>,
    pub bound: bool,
    pub ended: bool,
    pub created_at: Time,
}
#[derive(sqlx::FromRow)]
pub struct Attempt {
    pub id: i64,
    pub account_id: i64,
    pub ordinal: i64,
    pub acceptance: String,
    pub cause: Option<String>,
    pub cost: Option<String>,
    pub duration_ms: Option<i64>,
    pub first_output_ms: Option<i64>,
}
#[derive(sqlx::FromRow)]
pub struct Review {
    pub call_id: i64,
    pub reason: String,
    pub created_at: Time,
    pub resolved: bool,
    pub confirmed_units: Option<i64>,
    pub confirmed_input: Option<i64>,
    pub confirmed_cached_input: Option<i64>,
    pub confirmed_tier: Option<String>,
    pub requires_input: bool,
}
pub struct Diagnostic {
    pub call: Call,
    pub attempts: Vec<Attempt>,
    pub route: i64,
    pub excluded: Vec<i64>,
    pub review: Option<Review>,
}
#[derive(Default)]
pub struct Filter {
    pub from: Option<Time>,
    pub until: Option<Time>,
    pub group: Option<i64>,
    pub model: Option<String>,
    pub state: Option<String>,
    pub before: Option<(Time, i64)>,
    pub limit: i64,
}

impl PgUsage {
    pub async fn usage(&self, user: i64, id: Option<i64>, f: Filter) -> Result<Vec<Call>> {
        Ok(sqlx::query_as("SELECT * FROM metered_calls
            WHERE user_id=$1 AND ($2::bigint IS NULL OR id=$2)
            AND ($3::timestamptz IS NULL OR created_at>=$3) AND ($4::timestamptz IS NULL OR created_at<$4)
            AND ($5::bigint IS NULL OR group_id=$5) AND ($6::text IS NULL OR model=$6)
            AND ($7::text IS NULL OR state=$7) AND ($8::timestamptz IS NULL OR (created_at,id)<($8,$9))
            ORDER BY created_at DESC,id DESC LIMIT $10")
            .bind(user).bind(id).bind(f.from).bind(f.until).bind(f.group).bind(f.model).bind(f.state)
            .bind(f.before.map(|v|v.0)).bind(f.before.map(|v|v.1)).bind(f.limit).fetch_all(&self.ordinary).await?)
    }
    pub async fn reviews(&self, actor: &access::Actor) -> Result<Vec<Review>> {
        Ok(sqlx::query_as("SELECT * FROM review_details
            WHERE NOT resolved AND review_in_scope($1,$2,call_id) ORDER BY created_at DESC,call_id DESC")
            .bind(actor.id).bind(actor.revision).fetch_all(&self.ordinary).await?)
    }
    pub async fn diagnostic(&self, actor: &access::Actor, id: i64) -> Result<Diagnostic> {
        let mut tx = self.ordinary.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await?;
        let call =
            sqlx::query_as("SELECT * FROM metered_calls WHERE id=$1 AND review_in_scope($2,$3,id)")
                .bind(id)
                .bind(actor.id)
                .bind(actor.revision)
                .fetch_one(&mut *tx)
                .await?;
        let (route, excluded) = sqlx::query_as("SELECT route_id,excluded FROM quotes WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        let attempts = sqlx::query_as(
            "SELECT id,account_id,ordinal,acceptance,cause,cost::text,
            (extract(epoch FROM (first_output_at-started_at))*1000)::bigint first_output_ms,
            (extract(epoch FROM (finished_at-started_at))*1000)::bigint duration_ms
            FROM attempts WHERE call_id=$1 ORDER BY ordinal",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let review = sqlx::query_as("SELECT * FROM review_details WHERE call_id=$1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Diagnostic {
            call,
            attempts,
            route,
            excluded,
            review,
        })
    }
}

#[derive(sqlx::FromRow)]
pub struct GrantUsage {
    channel_supported: bool,
    pub rates: Vec<GrantRate>,
    pub tariff: serde_json::Value,
    pub price_factor: String,
    pub rpm: i32,
    pub grant_id: i64,
    pub as_of: Time,
    pub since: Time,
    pub calls: i64,
    pub amount: String,
    pub limits: Vec<GrantLimit>,
}

// PostgreSQL record fields in the order projected by the limits array.
pub type GrantLimit = (String, String, String, String, String, Option<Time>);

impl PgUsage {
    /// One snapshot for eligibility, today's settled charges and current
    /// limits. Never include a shared wallet, platform or account balance.
    pub async fn grant_usage(
        &self,
        digest: &[u8],
        source: std::net::IpAddr,
        dedicated: bool,
    ) -> Result<GrantUsage> {
        let usage: GrantUsage = sqlx::query_as(
            "WITH auth AS (SELECT * FROM active_grant($1,$2::text::inet,$3)), rules AS (
                SELECT h.*, CASE h.dimension WHEN '5h' THEN interval '5 hours'
                    WHEN 'day' THEN interval '24 hours' ELSE interval '168 hours' END AS span
                FROM hard_limits h JOIN auth g ON h.scope_kind='invocation' AND h.scope_id=g.id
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
                jsonb_build_object('revision',coalesce(t.revision,0)::text,'factor',t.factor::text,
                    'usage_only',t.usage_only,'enforce_grant_window',t.enforce_grant_window,
                    'periods',ARRAY(SELECT jsonb_build_object('layer',p.layer,'zone',p.zone,'weekdays',p.weekdays,
                        'start_minute',p.start_minute,'end_minute',p.end_minute,'factor',p.factor::text)
                        FROM tariff_periods p WHERE p.group_id=g.group_id AND p.revision=t.revision
                        ORDER BY p.layer,p.start_minute)) tariff,
                g.channel_supported,g.id AS grant_id,now() AS as_of,date_trunc('day',now(),'UTC') AS since,
                totals.calls,totals.amount,coalesce(m.price_factor,1)::text price_factor,coalesce(m.rpm_override,m.rpm) rpm,
                ARRAY(SELECT ROW(dimension,ceiling::text,used::text,held::text,
                    greatest(0,ceiling-used-held)::text,ends_at) FROM limits ORDER BY dimension) AS limits
            FROM auth g JOIN memberships m ON m.user_id=g.user_id AND m.group_id=g.group_id CROSS JOIN LATERAL (
                SELECT count(*) AS calls,coalesce(sum(amount),0)::text AS amount
                FROM report_calls WHERE grant_id=g.id AND state='settled'
                  AND created_at>=date_trunc('day',now(),'UTC') AND created_at<=now()
            ) totals CROSS JOIN LATERAL tariff_at(g.group_id,now()) t",
        )
        .bind(digest)
        .bind(source.to_canonical().to_string())
        .bind(dedicated)
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Authentication)?;
        if !usage.channel_supported {
            return Err(Error::Denied);
        }
        Ok(usage)
    }
}

pub type GrantRate = (
    String,
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    String,
);
