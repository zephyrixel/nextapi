use std::sync::OnceLock;
use std::sync::RwLock;
use std::time::{Duration, Instant};
use storage::pg::operations::LogLevel;

static LEVEL: OnceLock<RwLock<(Instant, u8)>> = OnceLock::new();

pub fn update(config: &LogLevel) {
    let level = match config.level.as_str() {
        "error" => 0,
        "info" => 2,
        "debug" => 3,
        _ => 1,
    };
    if let Ok(mut slot) = LEVEL
        .get_or_init(|| RwLock::new((Instant::now(), 1)))
        .write()
    {
        *slot = (
            Instant::now() + Duration::from_secs(config.seconds.max(0) as u64),
            level,
        );
    }
}

// Only numeric metadata is allowed, even in debug mode. Never log URLs,
// headers, request bodies or diagnostics from external services.
pub fn record(id: u64, status: u16, start: Instant) {
    let level = LEVEL
        .get()
        .and_then(|v| v.read().ok())
        .filter(|v| v.0 > Instant::now())
        .map_or(1, |v| v.1);
    if status >= 500 || (level >= 1 && status >= 400) || level >= 2 {
        if level == 3 {
            eprintln!(
                "request={id} status={status} duration_us={}",
                start.elapsed().as_micros()
            )
        } else {
            eprintln!("request={id} status={status}")
        }
    }
}

pub struct Maintenance {
    pub operations: storage::PgOperations,
    pub media_jobs: storage::PgMediaJobs,
    pub audit: storage::PgAudit,
    pub moderation_store: storage::PgModeration,
    pub telemetry: storage::PgTelemetry,
    pub rejections: std::sync::Arc<crate::http::Rejections>,
    pub integrations: crate::integrations::Configured,
    pub shutdown: tokio_util::sync::CancellationToken,
}

pub async fn maintain(app: Maintenance) {
    let mut reported = [0; 4];
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {_=app.shutdown.cancelled()=>break,_=tick.tick()=>{}}
        if let Ok(policy) = app.operations.log_level().await {
            update(&policy)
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
        let current = app.rejections.snapshot();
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
        if let Some(mailer) = app.integrations.as_ref().and_then(|i| i.email.as_ref())
            && (app.operations.schedule_reports().await.is_err()
                || mailer.deliver_notices(&app.operations).await.is_err())
        {
            eprintln!("report processing failed")
        }
    }
}
