use crate::{Services, http};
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
    let cancel = app.shutdown.clone();
    let worker = app.clone();
    let recovery = tokio::spawn(async move {
        if worker.store.supervise().await.is_err() {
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
    if app.integrations().is_some() {
        tasks.spawn(http::federation::maintain(app.clone()));
        tasks.spawn(http::payment::maintain(app.clone()));
        tasks.spawn(crate::mail::deliver(app.clone()));
        println!("integration ready");
    } else {
        println!("simulation ready");
    }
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
    if let Ok(Ok(pending)) = timeout(Duration::from_secs(2), app.store.pending()).await {
        eprintln!("pending calls {pending}")
    }
    result.map_err(|_| "server failed")
}
