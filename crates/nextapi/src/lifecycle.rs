use api::cli;
use futures_util::{StreamExt, future::BoxFuture, stream::FuturesUnordered};
use tokio::{
    net::TcpListener,
    signal,
    signal::unix::SignalKind,
    time::{Duration, timeout},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub(super) struct Worker {
    name: &'static str,
    run: BoxFuture<'static, ()>,
}

impl Worker {
    pub fn new(name: &'static str, run: impl Future<Output = ()> + Send + 'static) -> Self {
        Self {
            name,
            run: Box::pin(run),
        }
    }
}

pub(super) struct Server {
    pub tasks: TaskTracker,
    pub shutdown: CancellationToken,
    pub recovery: storage::PgRecovery,
    pub workers: Vec<Worker>,
    pub integration: bool,
}

impl Server {
    pub async fn serve(
        self,
        listener: TcpListener,
        routes: axum::Router,
    ) -> Result<(), &'static str> {
        let mut term =
            signal::unix::signal(SignalKind::terminate()).map_err(|_| cli::SIGNAL_FAILED)?;
        let mut interrupt =
            signal::unix::signal(SignalKind::interrupt()).map_err(|_| cli::SIGNAL_FAILED)?;
        let tasks = self.tasks;
        let cancel = self.shutdown;
        // Recovery must keep its connection and deadline snapshot throughout both drains.
        let supervisor = self.recovery.clone();
        let mut recovery = tokio::spawn(async move { supervisor.supervise().await });
        let mut workers = FuturesUnordered::new();
        for Worker { name, run } in self.workers {
            let handle = tasks.spawn(run);
            workers.push(async move { (name, handle.await) });
        }

        let server = axum::serve(
            listener,
            routes.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .with_graceful_shutdown(cancel.clone().cancelled_owned())
        .into_future();
        tokio::pin!(server);
        cli::ready(self.integration);
        let mut failed = false;
        let mut recovery_done = false;
        let stopped = tokio::select! {
            biased;
            _ = &mut recovery => {
                recovery_done = true;
                failed = true;
                eprintln!("recovery disconnected");
                None
            }
            _ = term.recv() => None,
            _ = interrupt.recv() => None,
            _ = cancel.cancelled() => None,
            Some((name, _)) = workers.next() => {
                eprintln!("{name} exited unexpectedly");
                failed = true;
                None
            }
            result = &mut server => Some(result),
        };
        cancel.cancel();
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
        let drain = async {
            while let Some((name, result)) = workers.next().await {
                if result.is_err() {
                    eprintln!("{name} failed during shutdown");
                    failed = true;
                }
            }
            tasks.wait().await;
        };
        if timeout(Duration::from_secs(15), drain).await.is_err() {
            eprintln!("unfinished intents handed to recovery");
        }
        if !recovery_done {
            recovery.abort();
            if !matches!(recovery.await, Err(err) if err.is_cancelled()) {
                eprintln!("recovery disconnected during shutdown");
                failed = true;
            }
        }
        if let Ok(Ok(pending)) = timeout(Duration::from_secs(2), self.recovery.pending()).await {
            eprintln!("pending calls {pending}");
        }
        if failed || result.is_err() {
            return Err(cli::SERVER_FAILED);
        }
        Ok(())
    }
}

#[cfg(feature = "fixtures")]
pub(super) async fn model(
    shutdown: CancellationToken,
) -> Result<(std::net::SocketAddr, Worker), &'static str> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| cli::LISTEN_FAILED)?;
    let address = listener.local_addr().map_err(|_| cli::LISTEN_FAILED)?;
    let worker = Worker::new("simulation model", async move {
        let _ = axum::serve(listener, api::http::fixtures::model())
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await;
    });
    Ok((address, worker))
}
