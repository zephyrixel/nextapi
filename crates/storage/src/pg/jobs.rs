//! Owner-scoped image operations. External jobs are never replayed by the
//! local producer, including after an interrupted handoff.
use super::*;
use gateway::chat::{Finish, Invocation, Lease};
use gateway::media::images::{Image, Task};
use gateway::{
    MediaJobs,
    media::{ImageAction, ImageChange, ImageState},
};
use sqlx::{Row, postgres::PgRow};

pub(super) fn task(row: &PgRow) -> sqlx::Result<Task> {
    Ok(Task {
        call_id: row.try_get("call_id")?,
        batch_id: row.try_get("batch_id")?,
        state: row
            .try_get::<&str, _>("state")?
            .parse()
            .map_err(|_| sqlx::Error::Decode("invalid image state".into()))?,
        retain_until: row.try_get("retain_until")?,
    })
}

impl PgMediaJobs {
    pub async fn image(&self, inv: &Invocation, job: i64, action: ImageAction) -> Result<Image> {
        let mut tx = self.ordinary.begin().await?;
        let image = act(&mut tx, inv, job, action, false).await?;
        tx.commit().await.map_err(|_| Error::CommitUnknown)?;
        Ok(image)
    }
}

pub(super) async fn act(
    tx: &mut Tx<'_>,
    inv: &Invocation,
    job: i64,
    action: ImageAction,
    batch: bool,
) -> Result<Image> {
    let root = finish::Root::lock(tx, job).await?;
    let mut image = load(tx, inv, job, matches!(action, ImageAction::Content)).await?;
    let state = image.task.state;
    match MediaJobs::change(root.lease, state, action, batch).ok_or(Error::Conflict)? {
        ImageChange::Keep => {}
        ImageChange::Cancel(cmd) => {
            image.task.state = ImageState::Cancelled;
            sqlx::query("UPDATE image_jobs SET state=$2,sealed=NULL WHERE call_id=$1 AND expires_at>clock_timestamp() RETURNING call_id")
                    .bind(job).bind(image.task.state.name()).fetch_optional(&mut **tx).await?.ok_or(Error::Conflict)?;
            finish::apply(tx, &root, cmd, gateway::FinishSource::Attempt).await?;
        }
        ImageChange::Delete => {
            image.task.state = ImageState::Deleted;
            sqlx::query("UPDATE image_jobs SET state=$2,output=NULL WHERE call_id=$1")
                .bind(job)
                .bind(image.task.state.name())
                .execute(&mut **tx)
                .await?;
            image.output = None;
        }
    }
    Ok(image)
}

pub(super) async fn load(
    tx: &mut Tx<'_>,
    inv: &Invocation,
    job: i64,
    content: bool,
) -> Result<Image> {
    // Scheduling and available balance do not govern access to paid
    // results. The producing attempt and its original scope still do.
    Ok(sqlx::query(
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
        .try_map(|row| Ok(Image {
            task: task(&row)?,
            platform: row.try_get("platform")?,
            output: row.try_get("output")?,
        }))
        .fetch_one(&mut **tx)
        .await?)
}

pub(super) async fn expire(tx: &mut Tx<'_>, lease: Lease) -> Result<Option<Finish>> {
    let id = lease.call.get();
    let row:Option<(String,bool)>=sqlx::query_as(
        "SELECT state,provider IS NOT NULL FROM image_jobs WHERE call_id=$1 AND expires_at<=clock_timestamp() FOR UPDATE"
    ).bind(id).fetch_optional(&mut **tx).await?;
    if let Some((state, external)) = row {
        let state = state.parse::<ImageState>().map_err(|_| Error::Invalid)?;
        if let Some(plan) = MediaJobs::expire_image(lease, state, external) {
            sqlx::query("UPDATE image_jobs SET output=$2,state=$3,sealed=NULL WHERE call_id=$1")
                .bind(id)
                .bind(plan.output)
                .bind(plan.state.name())
                .execute(&mut **tx)
                .await?;
            return Ok(Some(plan.finish));
        }
    }
    Ok(None)
}
