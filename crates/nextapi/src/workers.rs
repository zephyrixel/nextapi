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
