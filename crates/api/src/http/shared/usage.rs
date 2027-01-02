use crate::http::{
    dto::MeterValue,
    error::Error,
    page::{self, ListQuery, Page},
    write::id,
};
use application::usage::Read;
use gateway::usage::{Call, Filter};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Unsent,
    HeadersOnly,
    Bound,
    Ended,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BillingStatus {
    Unreserved,
    Held,
    Settled,
    Released,
    Review,
    HandedOff,
    Unknown,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CallView {
    /// Included in input_tokens. Absent when the provider did not attest a cache read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    pub id: String,
    pub model: String,
    pub delivery: Delivery,
    pub billing_status: BillingStatus,
    #[schema(required = true)]
    pub units: Option<Vec<MeterValue>>,
    #[schema(required = true)]
    pub amount: Option<String>,
    pub currency: String,
    pub created_at: String,
}

pub async fn usage_page(
    usage: &impl Read,
    actor: &access::Actor,
    mut q: ListQuery,
) -> Result<Page<CallView>> {
    let snapshot = q.snapshot("usage", actor.id, actor.revision)?;
    let filter = call_filter(q, &snapshot)?;
    let rows = usage.usage(actor.id, None, filter).await?;
    Ok(snapshot.page(rows.into_iter().map(view), |row| {
        format!("{}|{}", row.created_at, row.id)
    }))
}

pub(crate) fn call_filter(q: ListQuery, snapshot: &page::Snapshot) -> Result<Filter> {
    let (from, until) = snapshot.window(&q)?;
    Ok(Filter {
        from,
        until: Some(until),
        group: q.group_id.as_deref().map(id).transpose()?,
        state: q.status,
        model: q.model,
        before: snapshot.before.as_deref().map(page::position).transpose()?,
        limit: snapshot.fetch_limit(),
    })
}

pub(crate) fn view(row: Call) -> CallView {
    let units = row.quantities().map(|values| {
        values
            .map(|(dimension, value)| MeterValue {
                unit: row.meter.unit().as_str().into(),
                dimension: dimension.into(),
                value: value.to_string(),
            })
            .collect()
    });
    let billing_status = match row.state.as_str() {
        "settled" => BillingStatus::Settled,
        "review" => BillingStatus::Review,
        "released" => BillingStatus::Released,
        _ => BillingStatus::Held,
    };
    let delivery = if row.ended {
        Delivery::Ended
    } else if row.bound {
        Delivery::Bound
    } else {
        Delivery::Unsent
    };
    CallView {
        service_tier: row.service_tier,
        cached_input_tokens: row.cached_input,
        id: row.id.to_string(),
        model: row.model,
        delivery,
        billing_status,
        units,
        amount: row.amount,
        currency: "USD".into(),
        created_at: row.created_at.to_rfc3339(),
    }
}
