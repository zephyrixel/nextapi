use application::operations::Settings as _;
use std::time::Duration;
pub struct Maintenance {
    pub operations: storage::PgOperations,
    pub media_jobs: storage::PgMediaJobs,
    pub audit: storage::PgAudit,
    pub moderation_store: storage::PgModeration,
    pub telemetry: storage::PgTelemetry,
    pub shutdown: tokio_util::sync::CancellationToken,
}

pub async fn maintain(
    app: Maintenance,
    snapshot: impl Fn() -> [u64; 4],
    update_log: impl Fn(&str, i32),
    reports: impl AsyncFn() -> Result<(), ()>,
) {
    let mut reported = [0; 4];
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {_=app.shutdown.cancelled()=>break,_=tick.tick()=>{}}
        if let Ok(policy) = app.operations.log_level().await {
            update_log(&policy.level, policy.seconds)
        }
        if app.media_jobs.prune_media().await.is_err() {
            eprintln!("media retention failed")
        }
        if app.audit.prune_audit().await.is_err() {
            eprintln!("audit retention failed")
        }
        if app.moderation_store.expire_moderation().await.is_err() {
            eprintln!("moderation expiry failed")
        }
        let current = snapshot();
        if current != reported {
            let counts = std::array::from_fn(|i| current[i].wrapping_sub(reported[i]) as i64);
            // Keep the request path independent of storage. These are telemetry
            // counts, so a failed write must never trigger an ambiguous replay.
            reported = current;
            if app.telemetry.record_ingress(counts).await.is_err() {
                eprintln!("ingress reporting failed");
            }
        }
        if app.telemetry.maintain_minutes().await.is_err() {
            eprintln!("minute aggregation failed")
        }
        if reports().await.is_err() {
            eprintln!("report processing failed");
        }
    }
}

use tokio_util::sync::CancellationToken;

pub async fn refresh(
    dispatch: storage::PgDispatch,
    signals: storage::PgSignals,
    shutdown: CancellationToken,
) {
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {_=shutdown.cancelled()=>break,_=tick.tick()=>{}}
        if dispatch.refresh_candidates(false).await.is_err() {
            eprintln!("candidate refresh failed")
        }
        if signals.maintain_signals().await.is_err() {
            eprintln!("signal processing failed")
        }
    }
}
