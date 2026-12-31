use crate::{Services, http};
use axum::extract::FromRef;
use tokio::{
    net::TcpListener,
    signal,
    signal::unix::SignalKind,
    time::{Duration, timeout},
};

pub async fn serve(app: Services, listener: TcpListener) -> Result<(), &'static str> {
    let mut term =
        signal::unix::signal(SignalKind::terminate()).map_err(|_| "signal registration failed")?;
    let tasks = app.tasks.clone();
    tasks.spawn(crate::operations::maintain(app.clone()));
    let cancel = app.shutdown.clone();
    let worker = app.clone();
    let recovery = tokio::spawn(async move {
        if worker.recovery.supervise().await.is_err() {
            eprintln!("recovery disconnected");
            worker.shutdown.cancel()
        }
    });
    let server = axum::serve(
        listener,
        http::routes(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(cancel.clone().cancelled_owned())
    .into_future();
    tokio::pin!(server);
    match &app.deployment {
        crate::Deployment::Integration(config) => {
            crate::media::Runtime {
                config: config.clone(),
                jobs: app.media_jobs.clone(),
                routes: app.proxy_routes.clone(),
                downloads: app.downloads.clone(),
                shutdown: app.shutdown.clone(),
            }
            .start(&tasks);
            tasks.spawn(http::federation::checks::Checks::from_ref(&app).maintain());
            tasks.spawn(refunds(
                app.refunds.clone(),
                config.rails.clone(),
                app.shutdown.clone(),
            ));
            tasks.spawn(crate::mail::deliver(app.clone()));
            println!("integration ready");
        }
        #[cfg(feature = "fixtures")]
        crate::Deployment::Fixtures { .. } => println!("simulation ready"),
    }
    let service = app.clone();
    tasks.spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {_=service.shutdown.cancelled()=>break,_=tick.tick()=>{}}
            if service.dispatch.refresh_candidates(false).await.is_err() {
                eprintln!("candidate refresh failed")
            }
            if service.signals.maintain_signals().await.is_err() {
                eprintln!("signal processing failed")
            }
        }
    });
    let stopped = tokio::select! {
        _ = term.recv() => None,
        _ = signal::ctrl_c() => None,
        _ = cancel.cancelled() => None,
        result = &mut server => Some(result),
    };
    cancel.cancel();
    // Give active requests time to settle. A stalled client reading a body
    // cannot hold the process indefinitely after the listener has stopped.
    let result = match stopped {
        Some(result) => result,
        None => match timeout(Duration::from_secs(20), &mut server).await {
            Ok(result) => result,
            Err(_) => {
                eprintln!("HTTP drain deadline reached");
                Ok(())
            }
        },
    };
    tasks.close();
    if timeout(Duration::from_secs(15), tasks.wait())
        .await
        .is_err()
    {
        eprintln!("unfinished intents handed to recovery")
    }
    recovery.abort();
    let _ = recovery.await;
    if let Ok(Ok(pending)) = timeout(Duration::from_secs(2), app.recovery.pending()).await {
        eprintln!("pending calls {pending}")
    }
    result.map_err(|_| "server failed")
}

async fn refunds(
    store: storage::PgRefunds,
    rails: std::sync::Arc<[payments::Rail]>,
    shutdown: tokio_util::sync::CancellationToken,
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
