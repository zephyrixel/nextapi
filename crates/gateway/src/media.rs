//! Durable media decisions. A committed send is never a retryable poll.
pub mod admission;
pub mod images;
pub mod jobs;
pub mod realtime;
pub mod video;
pub mod voices;
use crate::{
    CallState,
    chat::{Finish, Lease, Proof, Usage},
};
use core_types::{CallId, InstantUtc};

pub struct MediaJobs;

#[derive(Debug, Eq, PartialEq)]
pub enum Delivery {
    Content,
    Wait,
    Accepted,
    Failed,
}

pub enum DownloadError {
    Pending,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageState {
    Queued,
    Sending,
    Completed,
    Cancelled,
    Deleted,
    Failed,
    Review,
}

impl std::str::FromStr for ImageState {
    type Err = ();

    fn from_str(state: &str) -> Result<Self, ()> {
        Ok(match state {
            "queued" => Self::Queued,
            "sending" => Self::Sending,
            "completed" => Self::Completed,
            "cancelled" => Self::Cancelled,
            "deleted" => Self::Deleted,
            "failed" => Self::Failed,
            "review" => Self::Review,
            _ => return Err(()),
        })
    }
}

impl ImageState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Sending => "sending",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Deleted => "deleted",
            Self::Failed => "failed",
            Self::Review => "review",
        }
    }
}

#[derive(Clone, Copy)]
pub enum ImageAction {
    Read,
    Content,
    Cancel,
    Delete,
}

pub enum ImageChange {
    Keep,
    Cancel(Finish),
    Delete,
}

#[derive(Clone, Copy, Debug)]
pub enum Failure {
    NotSent,
    Rejected,
    Unknown,
}

pub enum ImageSubmission {
    Output(Vec<u8>),
    Batch(String),
}

pub struct ImagePlan {
    pub state: ImageState,
    pub output: Option<Vec<u8>>,
    pub finish: Finish,
}

#[derive(Clone, Copy)]
pub enum ImageClaim {
    Sending(CallId),
    Poll { call: CallId, until: InstantUtc },
}

pub struct InvalidBatch;

pub struct ImageBatch<'a> {
    pub alias: &'a str,
    pub count: u8,
    pub source: ImageSource<'a>,
}

pub enum ImageSource<'a> {
    Local,
    Provider {
        provider: &'a str,
        protocol: &'a str,
        upstream: &'a str,
        sealed: Vec<u8>,
    },
}

impl ImageBatch<'_> {
    pub fn external(&self) -> bool {
        matches!(self.source, ImageSource::Provider { .. })
    }
}

pub trait ImageQueue: Sync {
    type Error;
    fn claim_image(
        &self,
    ) -> impl Future<Output = Result<Option<jobs::Pending>, Self::Error>> + Send;
    fn submitted_batch(
        &self,
        call: CallId,
        remote: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn publish_image(
        &self,
        claim: ImageClaim,
        output: Result<Vec<u8>, Failure>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

pub enum BatchTask {
    Poll {
        remote: String,
        until: InstantUtc,
    },
    Cleanup {
        input: String,
        output: Option<String>,
        until: InstantUtc,
    },
}

pub struct BatchJob {
    pub task: BatchTask,
    pub remote: jobs::Remote,
}

pub enum BatchStatus {
    Pending,
    Failed,
    Done(String),
}

pub trait BatchReader: Sync {
    fn status(&self, remote: &str) -> impl Future<Output = Option<BatchStatus>> + Send;
    fn result(&self, name: &str) -> impl Future<Output = Option<Result<Vec<u8>, Failure>>> + Send;
    fn delete(&self, name: &str) -> impl Future<Output = bool> + Send;
}

pub trait BatchQueue: ImageQueue {
    fn remote_batch(&self) -> impl Future<Output = Result<Option<BatchJob>, Self::Error>> + Send;
    fn batch_output(
        &self,
        call: CallId,
        until: InstantUtc,
        output: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn cleaned_batch(
        &self,
        call: CallId,
        until: InstantUtc,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

impl MediaJobs {
    pub const MAX_IMAGES: u8 = 4;

    pub fn validate_batch(batch: &ImageBatch<'_>) -> Result<(), InvalidBatch> {
        match batch.count {
            1 => Ok(()),
            2..=Self::MAX_IMAGES if batch.external() => Ok(()),
            _ => Err(InvalidBatch),
        }
    }

    pub fn change(
        lease: Lease,
        state: ImageState,
        action: ImageAction,
        batch: bool,
    ) -> Option<ImageChange> {
        use ImageAction::*;
        match (state, action) {
            (_, Read | Content)
            | (ImageState::Cancelled, Cancel)
            | (ImageState::Deleted, Delete) => Some(ImageChange::Keep),
            (ImageState::Queued, Cancel) => Some(ImageChange::Cancel(Finish {
                lease,
                proof: Proof::Rejected,
                cause: "cancelled",
            })),
            (ImageState::Completed, Delete) => Some(ImageChange::Delete),
            _ if batch => Some(ImageChange::Keep),
            _ => None,
        }
    }

    pub async fn produce<S: ImageQueue>(
        queue: &S,
        send: impl AsyncFnOnce(jobs::Pending) -> Result<ImageSubmission, Failure>,
    ) -> Result<bool, S::Error> {
        let Some(job) = queue.claim_image().await? else {
            return Ok(false);
        };
        let call = job.call;
        let result = match send(job).await {
            Ok(ImageSubmission::Batch(remote)) => {
                // A lost commit reply must not overwrite a durable remote binding.
                queue.submitted_batch(call, &remote).await?;
                return Ok(true);
            }
            Ok(ImageSubmission::Output(bytes)) => Ok(bytes),
            Err(error) => Err(error),
        };
        queue
            .publish_image(ImageClaim::Sending(call), result)
            .await?;
        Ok(true)
    }

    pub async fn poll_batch<S: BatchQueue, B: BatchReader>(
        queue: &S,
        open: impl AsyncFnOnce(jobs::Remote) -> Option<B>,
    ) -> Result<bool, S::Error> {
        let Some(BatchJob { task, remote }) = queue.remote_batch().await? else {
            return Ok(false);
        };
        let call = remote.call;
        let Some(reader) = open(remote).await else {
            return Ok(true);
        };
        match task {
            BatchTask::Cleanup {
                input,
                output,
                until,
            } => {
                if reader.delete(&input).await
                    && (match output {
                        Some(name) => reader.delete(&name).await,
                        None => true,
                    })
                {
                    queue.cleaned_batch(call, until).await?;
                }
            }
            BatchTask::Poll { remote, until } => {
                let output = match reader.status(&remote).await {
                    None | Some(BatchStatus::Pending) => return Ok(true),
                    Some(BatchStatus::Failed) => Err(Failure::Rejected),
                    Some(BatchStatus::Done(name)) => {
                        queue.batch_output(call, until, &name).await?;
                        let Some(bytes) = reader.result(&name).await else {
                            return Ok(true);
                        };
                        bytes
                    }
                };
                queue
                    .publish_image(ImageClaim::Poll { call, until }, output)
                    .await?;
            }
        }
        Ok(true)
    }

    pub fn image_result(lease: Lease, result: Result<Vec<u8>, Failure>) -> ImagePlan {
        let (state, output, proof, cause) = match result {
            Ok(bytes) => (
                ImageState::Completed,
                Some(bytes),
                Proof::Complete(units(1)),
                "image_produced",
            ),
            Err(Failure::Unknown) => (ImageState::Review, None, Proof::Unknown, "image_uncertain"),
            Err(Failure::NotSent) => (ImageState::Failed, None, Proof::NotSent, "image_rejected"),
            Err(Failure::Rejected) => (ImageState::Failed, None, Proof::Rejected, "image_rejected"),
        };
        ImagePlan {
            state,
            output,
            finish: Finish {
                lease,
                proof,
                cause,
            },
        }
    }

    pub fn expire_image(lease: Lease, state: ImageState, external: bool) -> Option<ImagePlan> {
        let failure = match state {
            ImageState::Queued if !external => {
                return Some(Self::image_result(lease, Ok(images::LOCAL_OUTPUT.to_vec())));
            }
            ImageState::Queued => Failure::NotSent,
            ImageState::Sending => Failure::Unknown,
            _ => return None,
        };
        let mut plan = Self::image_result(lease, Err(failure));
        plan.finish.cause = "image_expired";
        Some(plan)
    }
}

pub struct Launch<T> {
    pub id: i64,
    pub dispatch: Option<T>,
}

pub struct AcceptedJob<'a> {
    pub call: CallId,
    pub remote: &'a str,
}

pub enum ResultData<'a> {
    Cancelled,
    Rejected,
    NotSent,
    Unknown,
    Session(u32),
    Output {
        units: u32,
        mime: &'a str,
        sealed: Vec<u8>,
    },
    Response {
        usage: Usage,
        sealed: Vec<u8>,
    },
}

impl ResultData<'_> {
    pub fn has_output(&self) -> bool {
        matches!(self, Self::Output { .. } | Self::Response { .. })
    }
}

pub enum VideoSubmission {
    Accepted(String),
    Immediate(ResultData<'static>),
}

pub struct MediaSettlement<'a> {
    pub finish: Finish,
    pub output: Option<(&'a str, Vec<u8>)>,
}

#[derive(Clone, Copy)]
pub struct PollClaim {
    pub call: CallId,
    pub generation: i64,
}

pub trait VideoQueue: Sync {
    type Error;
    fn handoff(
        &self,
        accepted: AcceptedJob<'_>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn poll_media(&self) -> impl Future<Output = Result<Option<jobs::Job>, Self::Error>> + Send;
    fn defer_media(&self, claim: PollClaim)
    -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn finish_media(
        &self,
        claim: PollClaim,
        data: ResultData<'_>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

fn units(total: u32) -> Usage {
    Usage {
        total,
        input: None,
        cached_input: None,
        cache_written: None,
        tier: None,
    }
}

impl From<Failure> for ResultData<'_> {
    fn from(error: Failure) -> Self {
        match error {
            Failure::NotSent => Self::NotSent,
            Failure::Rejected => Self::Rejected,
            Failure::Unknown => Self::Unknown,
        }
    }
}

impl MediaJobs {
    pub fn ttl(operation: &str, bound: u32) -> Option<i32> {
        match operation {
            "tts" | "stt" | "video_read" => Some(150),
            "realtime" => i32::try_from(bound).ok()?.checked_add(45),
            "generations" | "edits" | "extensions" | "seedance" => Some(7200),
            _ => None,
        }
    }

    pub fn current(
        state: CallState,
        expired: bool,
        generation: i64,
        poll_valid: Option<bool>,
        claim: PollClaim,
        result: &ResultData<'_>,
    ) -> bool {
        if state != CallState::Running || expired || generation != claim.generation {
            return false;
        }
        // A confirmed remote cancellation does not need to wait for the first poll.
        match result {
            ResultData::Cancelled => poll_valid.is_some(),
            _ => matches!((generation, poll_valid), (0, None) | (1.., Some(true))),
        }
    }

    pub fn can_bind(state: CallState, expired: bool, bound: bool) -> bool {
        state == CallState::Running && !expired && !bound
    }

    /// Preparing a provider client is safe only for a fresh committed attempt.
    pub async fn launch<S: VideoQueue, T, E: From<S::Error>>(
        queue: &S,
        call: CallId,
        start: impl Future<Output = Result<(i64, bool), S::Error>>,
        prepare: impl AsyncFnOnce(i64) -> Result<T, E>,
    ) -> Result<Launch<T>, E> {
        let (id, fresh) = start.await?;
        if !fresh {
            return Ok(Launch { id, dispatch: None });
        }
        match prepare(id).await {
            Ok(value) => Ok(Launch {
                id,
                dispatch: Some(value),
            }),
            Err(e) => {
                queue
                    .finish_media(
                        PollClaim {
                            call,
                            generation: 0,
                        },
                        ResultData::NotSent,
                    )
                    .await?;
                Err(e)
            }
        }
    }

    pub async fn submit_video<S: VideoQueue>(
        queue: &S,
        call: CallId,
        send: impl Future<Output = Result<VideoSubmission, Failure>>,
    ) -> Result<bool, S::Error> {
        let claim = PollClaim {
            call,
            generation: 0,
        };
        match send.await {
            Ok(VideoSubmission::Accepted(remote)) => {
                queue
                    .handoff(AcceptedJob {
                        call,
                        remote: &remote,
                    })
                    .await?
            }
            Ok(VideoSubmission::Immediate(data)) => queue.finish_media(claim, data).await?,
            Err(error) => {
                queue.finish_media(claim, error.into()).await?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub async fn poll_video<S: VideoQueue>(
        queue: &S,
        poll: impl AsyncFnOnce(jobs::Job) -> Option<ResultData<'static>>,
    ) -> Result<bool, S::Error> {
        let Some(job) = queue.poll_media().await? else {
            return Ok(false);
        };
        let claim = job.claim;
        match poll(job).await {
            None => queue.defer_media(claim).await?,
            Some(data) => queue.finish_media(claim, data).await?,
        }
        Ok(true)
    }

    pub fn settle(lease: Lease, limit: i32, data: ResultData<'_>) -> MediaSettlement<'_> {
        let (proof, cause, output) = match data {
            ResultData::NotSent => (Proof::NotSent, "media_not_sent", None),
            ResultData::Cancelled | ResultData::Rejected => {
                (Proof::Rejected, "media_rejected", None)
            }
            ResultData::Unknown => (Proof::Unknown, "media_uncertain", None),
            ResultData::Response { usage, sealed } => (
                Proof::Complete(usage),
                "media_complete",
                Some(("application/json", sealed)),
            ),
            ResultData::Session(total) => (Proof::Complete(units(total)), "media_complete", None),
            ResultData::Output {
                units: total,
                mime,
                sealed,
            } => (
                Proof::Complete(units(total)),
                "media_complete",
                Some((mime, sealed)),
            ),
        };
        if let Proof::Complete(usage) = proof
            && (usage.total == 0 || i64::from(usage.total) > i64::from(limit))
        {
            return MediaSettlement {
                finish: Finish {
                    lease,
                    proof: Proof::Unknown,
                    cause: "media_usage_mismatch",
                },
                output: None,
            };
        }
        MediaSettlement {
            finish: Finish {
                lease,
                proof,
                cause,
            },
            output,
        }
    }
}
