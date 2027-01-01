use crate::{
    http::federation::checks::Checks, integrations::Integrations, mail, media, operations, workers,
};
use std::sync::Arc;
use tokio::{
    net::TcpListener,
    signal,
    signal::unix::SignalKind,
    time::{Duration, timeout},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub(crate) struct External {
    pub media: media::Runtime,
    pub checks: Checks,
    pub refunds: storage::PgRefunds,
    pub accounts: storage::PgAccounts,
    pub presence: storage::PgPresence,
    pub config: Arc<Integrations>,
}

pub(crate) struct Server {
    pub tasks: TaskTracker,
    pub shutdown: CancellationToken,
    pub recovery: storage::PgRecovery,
    pub maintenance: operations::Maintenance,
    pub dispatch: storage::PgDispatch,
    pub signals: storage::PgSignals,
    pub external: Option<External>,
}

impl Server {
    pub async fn serve(
        self,
        listener: TcpListener,
        routes: axum::Router,
    ) -> Result<(), &'static str> {
        let mut term = signal::unix::signal(SignalKind::terminate())
            .map_err(|_| "signal registration failed")?;
        let tasks = self.tasks;
        let cancel = self.shutdown;
        tasks.spawn(operations::maintain(self.maintenance));
        let supervisor = self.recovery.clone();
        let failed = cancel.clone();
        let recovery = tokio::spawn(async move {
            if supervisor.supervise().await.is_err() {
                eprintln!("recovery disconnected");
                failed.cancel()
            }
        });
        let server = axum::serve(
            listener,
            routes.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .with_graceful_shutdown(cancel.clone().cancelled_owned())
        .into_future();
        tokio::pin!(server);
        if let Some(external) = self.external {
            external.media.start(&tasks);
            tasks.spawn(external.checks.maintain());
            tasks.spawn(workers::refunds(
                external.refunds,
                external.config.rails.clone(),
                cancel.clone(),
            ));
            tasks.spawn(mail::deliver(
                external.config,
                external.accounts,
                external.presence,
                cancel.clone(),
            ));
            println!("integration ready");
        } else {
            println!("simulation ready");
        }
        tasks.spawn(workers::refresh(
            self.dispatch,
            self.signals,
            cancel.clone(),
        ));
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
        if let Ok(Ok(pending)) = timeout(Duration::from_secs(2), self.recovery.pending()).await {
            eprintln!("pending calls {pending}")
        }
        result.map_err(|_| "server failed")
    }
}
