//! Owner-scoped image operations. External jobs are never replayed by the
//! local producer, including after an interrupted handoff.
use super::*;
use gateway::chat::{Finish, Invocation, Proof};
use gateway::{
    MediaJobs,
    media::{ImageAction, ImageChange, ImageState},
};

#[derive(sqlx::FromRow)]
pub struct Image {
    pub call_id: i64,
    pub batch_id: i64,
    pub platform: String,
    pub state: String,
    pub retain_until: Time,
    pub output: Option<Vec<u8>>,
}

impl PgMediaJobs {
    pub async fn image(&self, inv: &Invocation, job: i64, action: ImageAction) -> Result<Image> {
        let mut tx = self.ordinary.begin().await?;
        let image = Image::act(&mut tx, inv, job, action, false).await?;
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
        batch: bool,
    ) -> Result<Self> {
        let root = finish::Root::lock(tx, job).await?;
        let mut image = Image::load(tx, inv, job, matches!(action, ImageAction::Content)).await?;
        let state = image
            .state
            .parse::<ImageState>()
            .map_err(|_| Error::Invalid)?;
        match MediaJobs::change(state, action, batch).ok_or(Error::Conflict)? {
            ImageChange::Keep => {}
            ImageChange::Cancel => {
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
            ImageChange::Delete => {
                sqlx::query("UPDATE image_jobs SET state='deleted',output=NULL WHERE call_id=$1")
                    .bind(job)
                    .execute(&mut **tx)
                    .await?;
                image.output = None;
                image.state = "deleted".into();
            }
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

pub(super) async fn complete(tx: &mut Tx<'_>, root: &finish::Root) -> Result<()> {
    const CARD:&[u8]=br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><rect width="64" height="64" fill="#172554"/><circle cx="32" cy="32" r="19" fill="#5eead4"/></svg>"##;
    let id = root.lease.call.get();
    let row:Option<(String,bool)>=sqlx::query_as(
        "SELECT state,provider IS NOT NULL FROM image_jobs WHERE call_id=$1 AND expires_at<=clock_timestamp() FOR UPDATE"
    ).bind(id).fetch_optional(&mut **tx).await?;
    if let Some((state, external)) = row {
        let state = state.parse::<ImageState>().map_err(|_| Error::Invalid)?;
        if let Some(plan) = MediaJobs::expire_image(root.lease, state, external, CARD) {
            sqlx::query("UPDATE image_jobs SET output=$2,state=$3,sealed=NULL WHERE call_id=$1")
                .bind(id)
                .bind(plan.output)
                .bind(plan.state.name())
                .execute(&mut **tx)
                .await?;
            finish::apply(tx, root, plan.finish, gateway::FinishSource::Attempt).await?;
        }
    }
    Ok(())
}
