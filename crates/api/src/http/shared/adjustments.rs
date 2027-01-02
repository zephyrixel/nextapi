use crate::http::{
    dto::{Money, Reference, usd_amount},
    error::Error,
    write::{WriteRequest, id, text},
};
pub type Adjustments = crate::http::Operation<
    (application::write::WriteMeta, ledger::Adjustment),
    ledger::AdjustmentId,
>;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Adjustment {
    pub owner_id: String,
    pub original_id: Option<String>,
    pub change: Money,
    pub reason: String,
}

pub async fn adjust(
    adjustments: &Adjustments,
    write: WriteRequest<'_>,
    body: Adjustment,
) -> Result<Reference> {
    let actor = write.actor;
    let op = write.metadata(None, &body)?;
    let adjustment = ledger::Adjustment {
        actor: actor.id.try_into()?,
        authority_revision: actor.revision,
        owner: id(&body.owner_id)?.try_into()?,
        original: match body.original_id {
            Some(value) => Some(id(&value)?.try_into()?),
            None => None,
        },
        change: usd_amount(body.change)?,
        reason: text(body.reason)?,
    };
    let result = adjustments((op, adjustment)).await?;
    Ok(Reference {
        id: result.get().to_string(),
        revision: "1".into(),
    })
}
