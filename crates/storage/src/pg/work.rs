//! Only local work can be retried on lease expiry. An external action that
//! may have been accepted must switch to a query or manual review.
use super::*;
use core_types::InstantUtc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Queue {
    Recovery,
    Projection,
    Notification,
    Refresh,
    Payment,
    Fulfillment,
    Refund,
    Media,
    Cleanup,
}

impl Queue {
    fn name(self) -> &'static str {
        match self {
            Self::Recovery => "recovery",
            Self::Projection => "projection",
            Self::Notification => "notification",
            Self::Refresh => "refresh",
            Self::Payment => "payment",
            Self::Fulfillment => "fulfillment",
            Self::Refund => "refund",
            Self::Media => "media",
            Self::Cleanup => "cleanup",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WorkerId(pub i64);
#[derive(Debug)]
pub struct Claim {
    pub id: i64,
    pub business_id: i64,
    pub step: i32,
    pub queue: Queue,
    pub owner: WorkerId,
    pub generation: i64,
    pub expires_at: InstantUtc,
}

pub enum WorkResult {
    Complete,
    RetryAt(InstantUtc),
    ConfirmExternal,
    Review,
}

#[derive(Clone)]
pub struct PgWork {
    pub(super) ordinary: PgPool,
}

impl PgWork {
    pub async fn claim(&self, queue: Queue, limit: u32, owner: WorkerId) -> Result<Vec<Claim>> {
        if !(1..=100).contains(&limit) || owner.0 <= 0 {
            return Err(Error::Invalid);
        }
        let rows: Vec<(i64, i64, i32, i64, Time)> = sqlx::query_as(
            "WITH due AS (
                SELECT id FROM work WHERE action_kind=$1 AND status='ready' AND available_at<=now()
                AND (owner IS NULL OR lease_until<=now())
                ORDER BY available_at,id LIMIT $2 FOR UPDATE SKIP LOCKED
            ) UPDATE work w SET owner=$3, generation=generation+1, attempts=attempts+1,
                lease_until=clock_timestamp()+interval '30 seconds'
              FROM due WHERE w.id=due.id
              RETURNING w.id,w.business_id,w.step,w.generation,w.lease_until",
        )
        .bind(queue.name())
        .bind(i64::from(limit))
        .bind(owner.0)
        .fetch_all(&self.ordinary)
        .await?;
        rows.into_iter()
            .map(|(id, business_id, step, generation, until)| {
                Ok(Claim {
                    id,
                    business_id,
                    step,
                    queue,
                    owner,
                    generation,
                    expires_at: InstantUtc::from_micros(until.timestamp_micros())
                        .map_err(|_| Error::Invalid)?,
                })
            })
            .collect()
    }

    pub async fn complete(&self, claim: Claim, result: WorkResult) -> Result<()> {
        let result = match result {
            WorkResult::Complete => sqlx::query(
                "DELETE FROM work WHERE id=$1 AND owner=$2 AND generation=$3 AND lease_until>clock_timestamp()")
                .bind(claim.id).bind(claim.owner.0).bind(claim.generation).execute(&self.ordinary).await?,
            result => {
                let (status,at) = match result {
                    WorkResult::RetryAt(at) => ("ready", Some(Time::from_timestamp_micros(at.as_micros()).ok_or(Error::Invalid)?)),
                    WorkResult::ConfirmExternal => ("uncertain", None),
                    WorkResult::Review => ("review", None),
                    WorkResult::Complete => unreachable!(),
                };
                sqlx::query("UPDATE work SET status=$4,available_at=coalesce($5,available_at),owner=NULL,lease_until=NULL
                    WHERE id=$1 AND owner=$2 AND generation=$3 AND lease_until>clock_timestamp()")
                    .bind(claim.id).bind(claim.owner.0).bind(claim.generation).bind(status).bind(at).execute(&self.ordinary).await?
            }
        };
        if result.rows_affected() == 1 {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }
}
