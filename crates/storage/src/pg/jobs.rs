//! Owner-scoped image operations. External jobs are never replayed by the
//! local producer, including after an interrupted handoff.
use super::*;
use gateway::chat::{Finish, Invocation, Proof};
use runs::{Staged, stage};

#[derive(sqlx::FromRow)]
pub struct Image {
    pub call_id: i64,
    pub batch_id: i64,
    pub platform: String,
    pub state: String,
    pub retain_until: Time,
    pub output: Option<Vec<u8>>,
}

impl PgStore {
    pub async fn enqueue_image(
        &self,
        cmd: Command,
        mut inv: Invocation,
        model: String,
    ) -> Result<i64> {
        let catalog = self
            .catalog_for(
                inv.group.get(),
                &model,
                None,
                gateway::meter::spec(gateway::meter::CallOperation::Image),
            )
            .await?;
        if !matches!(
            catalog.route.platform,
            gateway::chat::Platform::Simulated | gateway::chat::Platform::Compatible
        ) {
            return Err(Error::Denied);
        }
        let mut w = self.begin(cmd).await?;
        if w.fresh {
            inv.id = core_types::CallId::try_from(w.id)?;
            let plan = catalog.into_plan(inv, false, 1, None)?;
            let Staged::Ready(lease, _) = stage(&mut w.tx, plan.attempt(None), None).await? else {
                return Err(Error::Rate);
            };
            let i = plan.invocation();
            // The capacity rows are locked by A. A queued job consumes a
            // separate task allowance and no longer owns HTTP slots.
            let claimed=sqlx::query("INSERT INTO image_jobs(call_id,batch_id,owner_id,grant_id,group_id,account_id,platform,expires_at,retain_until)
                SELECT $1,$1,$2,$3,$4,$5,$6,clock_timestamp()+interval '2 seconds',clock_timestamp()+interval '1 day'
                WHERE (SELECT count(*) FROM image_jobs WHERE owner_id=$2 AND state='queued')
                    < (SELECT ceiling FROM capacity WHERE kind='user' AND resource_id=$2)
                AND (SELECT count(*) FROM image_jobs WHERE capacity_owner(account_id)=capacity_owner($5) AND state='queued')
                    < (SELECT ceiling FROM capacity WHERE kind='account' AND resource_id=capacity_owner($5))")
                .bind(w.id).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).bind(lease.account.get()).bind(plan.route().platform.as_str())
                .execute(&mut *w.tx).await?;
            if claimed.rows_affected() != 1 {
                return Err(Error::Rate);
            }
            slots::release(&mut w.tx, lease, false).await?;
        } else {
            // A replay discloses the job id. Apply the same current access
            // check as a metadata read, without reserving funds again.
            Image::load(&mut w.tx, &inv, w.id, false).await?;
        }
        w.commit().await
    }

    pub async fn image(&self, inv: &Invocation, job: i64, action: ImageAction) -> Result<Image> {
        let mut tx = self.ordinary.begin().await?;
        let image = Image::act(&mut tx, inv, job, action).await?;
        tx.commit().await.map_err(|_| Error::CommitUnknown)?;
        Ok(image)
    }
}

impl Image {
    pub(super) async fn act(
        tx: &mut Tx<'_>,
        inv: &Invocation,
        job: i64,
        action: ImageAction,
    ) -> Result<Self> {
        let root = finish::Root::lock(tx, job).await?;
        let mut image = Image::load(tx, inv, job, matches!(action, ImageAction::Content)).await?;
        match action {
            ImageAction::Read | ImageAction::Content => {}
            ImageAction::Cancel if image.state == "cancelled" => {}
            ImageAction::Cancel if image.state == "queued" => {
                sqlx::query("UPDATE image_jobs SET state='cancelled',sealed=NULL WHERE call_id=$1 AND expires_at>clock_timestamp() RETURNING call_id")
                    .bind(job).fetch_optional(&mut **tx).await?.ok_or(Error::Conflict)?;
                finish::apply(
                    tx,
                    &root,
                    Finish {
                        lease: root.lease,
                        proof: Proof::Rejected,
                        cause: "cancelled",
                    },
                    gateway::FinishSource::Attempt,
                )
                .await?;
                image.state = "cancelled".into();
            }
            ImageAction::Delete if matches!(image.state.as_str(), "completed" | "deleted") => {
                sqlx::query("UPDATE image_jobs SET state='deleted',output=NULL WHERE call_id=$1")
                    .bind(job)
                    .execute(&mut **tx)
                    .await?;
                image.output = None;
                image.state = "deleted".into();
            }
            _ => return Err(Error::Conflict),
        }
        Ok(image)
    }

    pub(super) async fn load(
        tx: &mut Tx<'_>,
        inv: &Invocation,
        job: i64,
        content: bool,
    ) -> Result<Self> {
        // Scheduling and available balance do not govern access to paid
        // results. The producing attempt and its original scope still do.
        Ok(sqlx::query_as(
            "SELECT j.call_id,j.batch_id,j.platform,j.state,j.retain_until,CASE WHEN $6 THEN j.output END AS output
            FROM image_jobs j
            JOIN calls c ON c.id=j.call_id AND c.dimension='images'
                AND (c.user_id,c.grant_id,c.group_id)=(j.owner_id,j.grant_id,j.group_id)
            JOIN attempts t ON t.call_id=c.id AND t.ordinal=c.generation AND t.account_id=j.account_id
            JOIN grants g ON g.id=j.grant_id AND g.user_id=j.owner_id AND g.group_id=j.group_id
            JOIN users u ON u.id=j.owner_id
            JOIN account_groups ag ON ag.account_id=j.account_id AND ag.group_id=j.group_id
            JOIN accounts a ON a.id=ag.account_id AND a.platform=j.platform
            JOIN channels ch ON ch.group_id=ag.group_id AND ch.platform=j.platform
            WHERE j.call_id=$1 AND j.owner_id=$2 AND j.grant_id=$3 AND j.group_id=$4
              AND j.retain_until>clock_timestamp() AND g.active AND u.enabled AND g.revision=$5
              AND (g.expires_at IS NULL OR g.expires_at>clock_timestamp())
            FOR UPDATE OF j FOR SHARE OF g,u,ag,a,ch",
        )
        .bind(job)
        .bind(inv.user.get())
        .bind(inv.grant.get())
        .bind(inv.group.get())
        .bind(inv.revision)
        .bind(content)
        .fetch_one(&mut **tx)
        .await?)
    }
}

#[derive(Clone, Copy)]
pub enum ImageAction {
    Read,
    Content,
    Cancel,
    Delete,
}

pub(super) async fn complete(tx: &mut Tx<'_>, root: &finish::Root) -> Result<()> {
    let id = root.lease.call.get();
    let expired = sqlx::query_scalar::<_, String>(
        "UPDATE image_jobs SET state=CASE state WHEN 'queued' THEN 'failed' ELSE 'review' END,sealed=NULL
         WHERE call_id=$1 AND provider IS NOT NULL AND state IN ('queued','sending')
           AND expires_at<=clock_timestamp() RETURNING state"
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(state) = expired {
        let proof = if state == "failed" {
            Proof::NotSent
        } else {
            Proof::Unknown
        };
        let cmd = Finish {
            lease: root.lease,
            proof,
            cause: "image_expired",
        };
        finish::apply(tx, root, cmd, gateway::FinishSource::Attempt).await?;
        return Ok(());
    }
    // Static test card. No prompt, foreign links or active content.
    const CARD:&[u8]=br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><rect width="64" height="64" fill="#172554"/><circle cx="32" cy="32" r="19" fill="#5eead4"/></svg>"##;
    let result = sqlx::query(
        "UPDATE image_jobs SET output=$2,state='completed'
        WHERE call_id=$1 AND state='queued' AND provider IS NULL AND expires_at<=clock_timestamp()",
    )
    .bind(id)
    .bind(CARD)
    .execute(&mut **tx)
    .await?;
    if result.rows_affected() == 1 {
        finish::apply(
            tx,
            root,
            Finish {
                lease: root.lease,
                proof: Proof::Complete(gateway::chat::Usage {
                    cache_written: None,
                    cached_input: None,
                    tier: None,
                    total: 1,
                    input: None,
                }),
                cause: "image_produced",
            },
            gateway::FinishSource::Attempt,
        )
        .await?;
    }
    Ok(())
}
