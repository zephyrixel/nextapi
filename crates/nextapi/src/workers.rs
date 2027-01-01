use tokio::time::Duration;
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

pub async fn refunds(
    store: storage::PgRefunds,
    rails: std::sync::Arc<[payments::Rail]>,
    shutdown: CancellationToken,
) {
    let mut tick = tokio::time::interval(Duration::from_secs(45));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {_=shutdown.cancelled()=>return,_=tick.tick()=>{}}
        if let Ok(ids) = store.pending_external_refunds().await {
            for action in ids {
                if shutdown.is_cancelled() {
                    return;
                }
                let _ = commerce::ProcessRefund::execute(&store, &rails, action).await;
            }
        }
    }
}
