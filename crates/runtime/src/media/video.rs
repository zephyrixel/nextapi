use super::{Error, Runtime, capability, client, failure};
use gateway::media::{Failure, ResultData, VideoSubmission};
use ledger::{Dimension, MeterSpec};
use providers::media::{self, Client};
use reqwest::Method;
use serde_json::{Value, json};
use storage::pg::production::Job;

pub const ARK: &str = "/api/v3/contents/generations/tasks";

pub async fn submit(
    sealing: &crate::sealing::Sealer,
    job: &Job,
    client: Client,
    mut input: Value,
) -> Result<VideoSubmission, Failure> {
    let ark = job.operation == "seedance";
    let path = if ark {
        ARK.to_owned()
    } else {
        format!("/v1/videos/{}", job.operation)
    };
    input["model"] = json!(job.upstream);
    let result =
        async { media::json(client.request(Method::POST, &path)?.json(&input)).await }.await;
    let reply = result.map_err(failure)?;
    if rejected(&reply) {
        return Err(Failure::Rejected);
    }
    let remote = if ark { "id" } else { "request_id" };
    if job.meter == MeterSpec::VIDEO && reply.get(remote).is_none() {
        return Ok(VideoSubmission::Immediate(grok_output(
            sealing, job, &reply,
        )?));
    }
    let remote = media::handle(&reply[remote]).map_err(failure)?;
    Ok(VideoSubmission::Accepted(remote.to_owned()))
}

fn rejected(reply: &Value) -> bool {
    matches!(
        reply["status"].as_str(),
        Some("failed" | "cancelled" | "canceled" | "expired")
    )
}

fn grok_output(
    sealing: &crate::sealing::Sealer,
    job: &Job,
    reply: &Value,
) -> Result<ResultData<'static>, Failure> {
    match providers::grok::video_result(&job.model, reply)
        .ok()
        .and_then(|(bytes, fact)| {
            gateway::meter::media_units(job.meter, fact).map(|units| (bytes, units))
        }) {
        Some((bytes, units)) => output(sealing, job, units, "application/json", bytes),
        None => Ok(ResultData::Unknown),
    }
}

fn output(
    sealing: &crate::sealing::Sealer,
    job: &Job,
    units: u32,
    mime: &'static str,
    data: Vec<u8>,
) -> Result<ResultData<'static>, Failure> {
    let sealed = sealing
        .seal_artifact(job.id, data)
        .map_err(|_| Failure::Unknown)?;
    Ok(ResultData::Output {
        units,
        mime,
        sealed,
    })
}
pub fn resolution(meter: MeterSpec) -> Option<String> {
    match meter.dimension() {
        Dimension::Video { height } => Some(format!("{height}p")),
        _ => None,
    }
}

pub(super) async fn poll(
    app: &Runtime,
    job: &mut Job,
) -> Result<Option<ResultData<'static>>, Error> {
    let ark = job.operation == "seedance";
    let grok = job.meter == MeterSpec::VIDEO;
    let c = client(
        &app.config,
        &app.sealing,
        &app.routes,
        &mut job.access,
        &job.model,
        if grok {
            "video"
        } else {
            capability(&job.operation)
        },
        Some(&job.upstream),
    )
    .await?;
    let remote = job.remote_id.as_deref().ok_or(Error::Conflict)?;
    let path = if ark {
        format!("{ARK}/{remote}")
    } else {
        format!("/v1/videos/{remote}")
    };
    let reply = media::json(c.request(Method::GET, &path).map_err(|_| Error::Upstream)?)
        .await
        .map_err(|_| Error::Upstream)?;
    match reply["status"].as_str() {
        _ if rejected(&reply) => Ok(Some(ResultData::Rejected)),
        Some("done" | "completed" | "succeeded") if grok => {
            Ok(grok_output(&app.sealing, job, &reply).ok())
        }
        Some("done" | "completed" | "succeeded") => {
            let _permit = app.downloads.try_acquire().map_err(|_| Error::Capacity)?;
            let bytes = c.video(&reply, ark).await.map_err(|_| Error::Upstream)?;
            let Some(duration) = media::video_duration(&bytes) else {
                return Ok(Some(ResultData::Unknown));
            };
            let units = if ark {
                reply["usage"]["completion_tokens"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
            } else {
                let video = &reply["video"];
                if video["resolution"]
                    .as_str()
                    .is_some_and(|s| Some(s) != resolution(job.meter).as_deref())
                {
                    None
                } else {
                    gateway::meter::media_units(job.meter, duration)
                }
            };
            Ok(output(
                &app.sealing,
                job,
                units.unwrap_or_default(),
                "video/mp4",
                bytes,
            )
            .ok())
        }
        _ => Ok(None),
    }
}
