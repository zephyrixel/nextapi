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
    .with_graceful_shutdown(async move {
        tokio::select! {
            _=term.recv()=>{},
            _=signal::ctrl_c()=>{},
            _=cancel.cancelled()=>{},
        }
        cancel.cancel();
    });
    if app.integrations().is_some() {
        tasks.spawn(http::federation::maintain(app.clone()));
        tasks.spawn(http::payment::maintain(app.clone()));
        println!("integration ready");
    } else {
        println!("simulation ready");
    }
    server.await.map_err(|_| "server failed")?;
    tasks.close();
    if timeout(Duration::from_secs(15), tasks.wait())
        .await
        .is_err()
    {
        eprintln!("unfinished intents handed to recovery")
    }
    recovery.abort();
    if let Ok(pending) = app.store.pending().await {
        eprintln!("pending calls {pending}")
    }
    Ok(())
}
