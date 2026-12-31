//! Durable media. Only a fresh committed intent can submit to the provider.
//! Poll claims can expire. A late claimant cannot overwrite a newer result.
use super::*;
use gateway::chat::{Finish, Invocation, Plan, Proof, Usage};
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

pub enum ResultData<'a> {
    Rejected,
    NotSent,
    Unknown,
    Output {
        units: u32,
        mime: &'a str,
        sealed: Vec<u8>,
    },
    Session(u32),
    Response {
        usage: Usage,
        sealed: Vec<u8>,
    },
}

pub struct PgMediaJobs {
    pub(super) settlement: PgPool,
}

impl PgMediaJobs {
    pub async fn handoff(&self, job: gateway::AcceptedJob<'_>) -> Result<()> {
        // Serialize with finish_media in call -> job order.
        sqlx::query(
            "WITH running AS (
                SELECT id FROM calls WHERE id=$1 AND state='running' FOR UPDATE
            )
            UPDATE media_jobs j SET remote_id=$2,next_poll=clock_timestamp()
            FROM running c WHERE j.call_id=c.id AND j.remote_id IS NULL RETURNING j.call_id",
        )
        .bind(job.call.get())
        .bind(job.remote)
        .fetch_one(&self.settlement)
        .await?;
        Ok(())
    }
}

impl PgStore {
    pub async fn stage_video(&self, cmd: Command, i: &Invocation, sealed: Vec<u8>) -> Result<i64> {
        let mut w = self.begin(cmd).await?;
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

    pub async fn start_media(
        &self,
        cmd: Command,
        plan: &Plan,
        provider: &str,
        upstream: &str,
        operation: &str,
        binding: Option<i64>,
    ) -> Result<(i64, bool)> {
        let mut w = self.begin(cmd).await?;
        let fresh = w.fresh;
        if fresh {
            let i = plan.invocation();
            if w.id != i.id.get() {
                return Err(Error::Invalid);
            }
            let Staged::Ready(lease, _) = stage(&mut w.tx, plan.attempt(None), None).await? else {
                return Err(Error::Rate);
            };
            let ttl = match operation {
                "tts" | "stt" | "video_read" => 150,
                "realtime" => i32::try_from(plan.bound()).map_err(|_| Error::Invalid)? + 45,
                _ => 7200,
            };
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
        Ok((w.commit().await?, fresh))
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

    pub async fn poll_media(&self, id: Option<i64>) -> Result<Option<(i64, i64)>> {
        Ok(sqlx::query_as("WITH due AS (SELECT call_id FROM media_jobs WHERE next_poll<=clock_timestamp()
             AND ($1::bigint IS NULL OR call_id=$1) ORDER BY next_poll LIMIT 1 FOR UPDATE SKIP LOCKED)
             UPDATE media_jobs j SET claim=claim+1,next_poll=clock_timestamp()+interval '90 seconds'
             FROM due WHERE j.call_id=due.call_id RETURNING j.call_id,j.claim")
             .bind(id).fetch_optional(&self.ordinary).await?)
    }
    pub async fn defer_media(&self, job: &Job) -> Result<()> {
        sqlx::query(
            "UPDATE media_jobs SET next_poll=clock_timestamp()+interval '10 seconds'
            WHERE call_id=$1 AND claim=$2 AND next_poll IS NOT NULL",
        )
        .bind(job.id)
        .bind(job.claim)
        .execute(&self.ordinary)
        .await?;
        Ok(())
    }

    pub async fn finish_media(&self, id: i64, claim: i64, data: ResultData<'_>) -> Result<()> {
        let mut tx = self.settlement.begin().await?;
        let root = finish::Root::lock(&mut tx, id).await?;
        let limit: i32 = sqlx::query_scalar(
            "SELECT ceiling FROM media_jobs j JOIN calls c ON c.id=j.call_id
            WHERE j.call_id=$1 AND j.claim=$2 AND c.state='running' FOR UPDATE OF j",
        )
        .bind(id)
        .bind(claim)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Stale)?;
        let (proof, cause) = match data {
            ResultData::NotSent => (Proof::NotSent, "media_not_sent"),
            ResultData::Rejected => (Proof::Rejected, "media_rejected"),
            ResultData::Unknown => (Proof::Unknown, "media_uncertain"),
            product => {
                let (usage, output) = match product {
                    ResultData::Response { usage, sealed } => {
                        (usage, Some(("application/json", sealed)))
                    }
                    ResultData::Session(units) | ResultData::Output { units, .. } => {
                        let output = if let ResultData::Output { mime, sealed, .. } = product {
                            Some((mime, sealed))
                        } else {
                            None
                        };
                        (
                            Usage {
                                total: units,
                                input: None,
                                cached_input: None,
                                cache_written: None,
                                tier: None,
                            },
                            output,
                        )
                    }
                    _ => return Err(Error::Invalid),
                };
                if usage.total == 0 || i64::from(usage.total) > i64::from(limit) {
                    (Proof::Unknown, "media_usage_mismatch")
                } else {
                    if let Some((mime, sealed)) = output {
                        sqlx::query("UPDATE media_jobs SET next_poll=NULL,sealed=$2,mime=$3,retain_until=now()+interval '24 hours' WHERE call_id=$1")
                            .bind(id).bind(sealed).bind(mime).execute(&mut *tx).await?;
                    }
                    (Proof::Complete(usage), "media_complete")
                }
            }
        };
        finish::apply(
            &mut tx,
            &root,
            Finish {
                lease: root.lease,
                proof,
                cause,
            },
            gateway::FinishSource::Attempt,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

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
