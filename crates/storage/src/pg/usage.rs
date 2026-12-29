use super::*;
#[derive(sqlx::FromRow)]
pub struct Call {
    pub id: i64,
    pub model: String,
    pub dimension: String,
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
    pub duration_ms: i64,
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

impl PgStore {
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
    pub async fn reviews(&self, actor: &identity::Actor) -> Result<Vec<Review>> {
        Ok(sqlx::query_as("SELECT * FROM review_details
            WHERE NOT resolved AND review_in_scope($1,$2,call_id) ORDER BY created_at DESC,call_id DESC")
            .bind(actor.id).bind(actor.revision).fetch_all(&self.ordinary).await?)
    }
    pub async fn diagnostic(&self, actor: &identity::Actor, id: i64) -> Result<Diagnostic> {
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
            (extract(epoch FROM (coalesce(finished_at,now())-started_at))*1000)::bigint duration_ms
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
