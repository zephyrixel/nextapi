//! Durable media. Only a fresh committed intent can submit to the provider.
//! Poll claims can expire. A late claimant cannot overwrite a newer result.
use super::*;
use gateway::{
    MediaJobs,
    chat::{Invocation, Plan},
    media::{PollClaim, ResultData, VideoQueue},
};
use runs::{Staged, stage};

#[derive(sqlx::FromRow)]
pub struct Access {
    pub owner_id: i64,
    pub provider: String,
    pub sealed: Vec<u8>,
    #[sqlx(flatten)]
    pub egress: monitor::Egress,
}

#[derive(sqlx::FromRow)]
pub struct Job {
    pub id: i64,
    pub operation: String,
    pub model: String,
    pub upstream: String,
    pub remote_id: Option<String>,
    #[sqlx(rename = "dimension", try_from = "String")]
    pub meter: ::ledger::MeterSpec,
    pub ceiling: i32,
    pub claim: i64,
    #[sqlx(flatten)]
    pub access: Access,
}

#[derive(sqlx::FromRow)]
pub struct Artifact {
    pub state: String,
    pub operation: String,
    pub model: String,
    pub mime: Option<String>,
    pub sealed: Option<Vec<u8>>,
    pub units: Option<i64>,
    #[sqlx(rename = "dimension", try_from = "String")]
    pub meter: ::ledger::MeterSpec,
}

impl Job {
    pub fn poll_claim(&self) -> Result<PollClaim> {
        Ok(PollClaim {
            call: self.id.try_into()?,
            generation: self.claim,
        })
    }
}

#[derive(Clone)]
pub struct PgMediaJobs {
    pub(super) ordinary: PgPool,
    pub(super) settlement: PgPool,
}

impl PgMediaJobs {
    pub async fn stage_video(
        &self,
        meta: WriteMeta,
        i: &Invocation,
        sealed: Vec<u8>,
    ) -> Result<i64> {
        let cmd = Command::invocation(meta, i, "stage_video", Some(i.id.get()));
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT 1 FROM users WHERE id=$1 AND enabled FOR NO KEY UPDATE")
                .bind(i.user.get())
                .fetch_one(&mut *w.tx)
                .await?;
            sqlx::query("INSERT INTO video_files(id,owner_id,grant_id,group_id,sealed)
                SELECT $1,$2,$3,$4,$5 WHERE (SELECT count(*) FROM video_files WHERE owner_id=$2 AND expires_at>now())<8 RETURNING id")
                .bind(w.id).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).bind(sealed)
                .fetch_optional(&mut *w.tx).await?.ok_or(Error::Rate)?;
        }
        w.commit().await
    }

    pub async fn video_file(&self, i: &Invocation, id: i64) -> Result<Vec<u8>> {
        Ok(sqlx::query_scalar("SELECT sealed FROM video_files WHERE id=$1 AND owner_id=$2 AND grant_id=$3 AND group_id=$4 AND expires_at>now()")
            .bind(id).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).fetch_one(&self.ordinary).await?)
    }

    pub async fn delete_video(&self, i: &Invocation, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM video_files WHERE id=$1 AND owner_id=$2 AND grant_id=$3 AND group_id=$4 RETURNING id")
            .bind(id).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).fetch_one(&self.ordinary).await?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub enum MediaOperation {
    Speech,
    Transcription,
    Realtime,
    Seedance,
    Video,
    VideoEdit,
    VideoExtension,
    GrokVideo,
    VideoRead,
}

impl MediaOperation {
    pub fn name(self) -> &'static str {
        match self {
            Self::Speech => "tts",
            Self::Transcription => "stt",
            Self::Realtime => "realtime",
            Self::Seedance => "seedance",
            Self::Video | Self::GrokVideo => "generations",
            Self::VideoEdit => "edits",
            Self::VideoExtension => "extensions",
            Self::VideoRead => "video_read",
        }
    }

    fn action(self) -> &'static str {
        match self {
            Self::Seedance | Self::Video | Self::VideoEdit | Self::VideoExtension => {
                "generate_video"
            }
            Self::GrokVideo => "grok_video",
            operation => operation.name(),
        }
    }
}

impl PgMediaJobs {
    pub async fn start_media(
        &self,
        meta: WriteMeta,
        plan: &Plan,
        provider: &str,
        upstream: &str,
        operation: MediaOperation,
        binding: Option<i64>,
    ) -> Result<(i64, bool)> {
        let i = plan.invocation();
        let cmd = Command::invocation(meta, i, operation.action(), Some(i.id.get()));
        let mut w = command::begin(&self.ordinary, cmd).await?;
        let operation = operation.name();
        let fresh = w.fresh;
        if fresh {
            if w.id != i.id.get() {
                return Err(Error::Invalid);
            }
            let Staged::Ready(lease, _) = stage(&mut w.tx, plan.attempt(None), None).await? else {
                return Err(Error::Rate);
            };
            let ttl = MediaJobs::ttl(operation, plan.bound()).ok_or(Error::Invalid)?;
            sqlx::query(
                "INSERT INTO media_jobs(call_id,operation,provider,upstream,binding_id,ceiling)
                SELECT $1,$2,$3,$4,binding_id,$5 FROM account_authorizations
                WHERE account_id=capacity_owner($6) AND provider=$3 AND generation=$7
                AND ($8::bigint IS NULL OR binding_id=$8) RETURNING call_id",
            )
            .bind(w.id)
            .bind(operation)
            .bind(provider)
            .bind(upstream)
            .bind(i32::try_from(plan.bound()).map_err(|_| Error::Invalid)?)
            .bind(lease.account.get())
            .bind(plan.authorization(lease.account))
            .bind(binding)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Stale)?;
            sqlx::query("WITH expiry AS (UPDATE calls SET expires_at=clock_timestamp()+make_interval(secs=>$2) WHERE id=$1 RETURNING expires_at)
                UPDATE slot SET expires_at=expiry.expires_at FROM expiry WHERE holder=$1")
                .bind(w.id).bind(f64::from(ttl)).execute(&mut *w.tx).await?;
        }
        w.commit_intent(&self.ordinary).await
    }

    pub(super) async fn commit_media(
        &self,
        mut tx: Tx<'_>,
        root: &finish::Root,
        cmd: gateway::chat::Finish,
    ) -> Result<()> {
        let state = finish::apply(&mut tx, root, cmd, gateway::FinishSource::Attempt)
            .await?
            .ok_or(Error::Stale)?;
        if tx.commit().await.is_err() {
            let recorded: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM calls WHERE id=$1 AND generation=$2 AND state=$3)",
            )
            .bind(root.lease.call.get())
            .bind(root.lease.generation)
            .bind(state.as_str())
            .fetch_one(&self.settlement)
            .await?;
            if !recorded {
                return Err(Error::CommitUnknown);
            }
        }
        Ok(())
    }

    pub async fn media_job(&self, id: i64) -> Result<Job> {
        Ok(sqlx::query_as("SELECT c.id,j.operation,c.model,j.upstream,j.remote_id,c.dimension,j.ceiling,j.claim,
            r.owner_id,r.provider,r.sealed,r.proxy_name proxy,r.groups
            FROM media_jobs j JOIN calls c ON c.id=j.call_id JOIN attempts a ON a.call_id=c.id AND a.ordinal=c.generation
            JOIN quotes q ON q.id=c.id JOIN users u ON u.id=c.user_id AND u.enabled
            JOIN grants k ON k.id=c.grant_id AND k.user_id=c.user_id AND k.group_id=c.group_id AND k.active
            JOIN memberships m ON m.group_id=c.group_id AND m.user_id=c.user_id
            JOIN media_routes r ON r.group_id=c.group_id AND r.account_id=a.account_id AND r.model=c.model
                AND r.binding_id=j.binding_id AND r.provider=j.provider
            WHERE j.call_id=$1 AND c.state='running' AND c.expires_at>clock_timestamp()
             AND k.revision=q.grant_revision AND (k.expires_at IS NULL OR k.expires_at>clock_timestamp())")
            .bind(id).fetch_one(&self.ordinary).await?)
    }

    pub(super) async fn reserve_poll(&self) -> Result<Option<(i64, i64)>> {
        Ok(sqlx::query_as(
            "WITH due AS (SELECT call_id FROM media_jobs WHERE next_poll<=clock_timestamp()
             ORDER BY next_poll LIMIT 1 FOR UPDATE SKIP LOCKED)
             UPDATE media_jobs j SET claim=claim+1,next_poll=clock_timestamp()+interval '90 seconds'
             FROM due WHERE j.call_id=due.call_id RETURNING j.call_id,j.claim",
        )
        .fetch_optional(&self.ordinary)
        .await?)
    }
}

impl VideoQueue for PgMediaJobs {
    type Job = Job;
    type Error = Error;

    async fn handoff(&self, job: gateway::AcceptedJob<'_>) -> Result<()> {
        let mut tx = self.settlement.begin().await?;
        let root = finish::Root::lock(&mut tx, job.call.get()).await?;
        let bound: bool = sqlx::query_scalar(
            "SELECT remote_id IS NOT NULL FROM media_jobs WHERE call_id=$1 FOR UPDATE",
        )
        .bind(job.call.get())
        .fetch_one(&mut *tx)
        .await?;
        if !MediaJobs::can_bind(root.state, root.expired, bound) {
            return Err(Error::Missing);
        }
        sqlx::query(
            "UPDATE media_jobs SET remote_id=$2,next_poll=clock_timestamp() WHERE call_id=$1",
        )
        .bind(job.call.get())
        .bind(job.remote)
        .execute(&mut *tx)
        .await?;
        if tx.commit().await.is_err() {
            let remote: Option<String> =
                sqlx::query_scalar("SELECT remote_id FROM media_jobs WHERE call_id=$1")
                    .bind(job.call.get())
                    .fetch_one(&self.settlement)
                    .await?;
            if remote.as_deref() != Some(job.remote) {
                return Err(Error::CommitUnknown);
            }
        }
        Ok(())
    }

    async fn poll_media(&self) -> Result<Option<(PollClaim, Job)>> {
        let Some((id, generation)) = self.reserve_poll().await? else {
            return Ok(None);
        };
        let job = self.media_job(id).await?;
        if job.claim != generation {
            return Err(Error::Stale);
        }
        Ok(Some((job.poll_claim()?, job)))
    }

    async fn defer_media(&self, claim: PollClaim) -> Result<()> {
        sqlx::query(
            "UPDATE media_jobs SET next_poll=clock_timestamp()+interval '10 seconds'
            WHERE call_id=$1 AND claim=$2 AND next_poll>clock_timestamp() RETURNING call_id",
        )
        .bind(claim.call.get())
        .bind(claim.generation)
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Stale)?;
        Ok(())
    }

    async fn finish_media(&self, claim: PollClaim, data: ResultData<'_>) -> Result<()> {
        let id = claim.call.get();
        let mut tx = self.settlement.begin().await?;
        let root = finish::Root::lock(&mut tx, id).await?;
        let (limit, current, poll_valid): (i32, i64, Option<bool>) =
            sqlx::query_as("SELECT ceiling,claim,next_poll>clock_timestamp() FROM media_jobs WHERE call_id=$1 FOR UPDATE")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
        if !MediaJobs::current(root.state, root.expired, current, poll_valid, claim, &data) {
            return Err(Error::Stale);
        }
        let plan = MediaJobs::settle(root.lease, limit, data);
        if let Some((mime, sealed)) = plan.output {
            sqlx::query("UPDATE media_jobs SET next_poll=NULL,sealed=$2,mime=$3,retain_until=now()+interval '24 hours' WHERE call_id=$1")
                .bind(id).bind(sealed).bind(mime).execute(&mut *tx).await?;
        }
        self.commit_media(tx, &root, plan.finish).await
    }
}

impl PgMediaJobs {
    pub async fn artifact(&self, i: &Invocation, id: i64, content: bool) -> Result<Artifact> {
        Ok(sqlx::query_as("SELECT c.state,c.model,j.operation,c.dimension,c.units,j.mime,
            CASE WHEN $5 AND j.retain_until>now() THEN j.sealed END sealed
            FROM calls c JOIN media_jobs j ON j.call_id=c.id WHERE c.id=$1 AND c.user_id=$2 AND c.grant_id=$3 AND c.group_id=$4")
            .bind(id).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).bind(content).fetch_one(&self.ordinary).await?)
    }

    pub async fn prune_media(&self) -> Result<()> {
        sqlx::query("DELETE FROM video_files WHERE id IN (SELECT id FROM video_files WHERE expires_at<=now() LIMIT 64)")
            .execute(&self.ordinary).await?;
        sqlx::query(
            "UPDATE media_jobs SET sealed=NULL,mime=NULL,retain_until=NULL
            WHERE call_id IN (SELECT call_id FROM media_jobs WHERE retain_until<=now() LIMIT 64)",
        )
        .execute(&self.ordinary)
        .await?;
        sqlx::query("UPDATE voice_profiles SET state='review' WHERE state IN ('creating','updating','deleting') AND updated_at<now()-interval '5 minutes'")
            .execute(&self.ordinary).await?;
        Ok(())
    }
}
