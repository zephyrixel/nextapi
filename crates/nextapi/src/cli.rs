use crate::{config::Config, *};
use tokio::net::TcpListener;

pub async fn run() -> Result<(), &'static str> {
    let mut args = std::env::args().skip(1);
    let command = args
        .next()
        .ok_or("expected preflight, init, serve or export-contract")?;
    if args.next().is_some() {
        return Err("unexpected arguments");
    }
    match command.as_str() {
        "export-contract" => {
            println!(
                "{}",
                http::contract()
                    .to_json()
                    .map_err(|_| "contract export failed")?
            );
            return Ok(());
        }
        "preflight" | "init" | "serve" => {}
        _ => return Err("unrecognized command"),
    }
    let config = Config::load()?;
    let store = PgStore::connect(&config.database)
        .await
        .map_err(|_| "database unavailable")?;
    let waiting = RedisWaitRoom::connect(&config.redis)
        .await
        .map_err(|_| "wait service unavailable")?;
    if command != "serve" {
        waiting
            .ping()
            .await
            .map_err(|_| "wait service unavailable")?;
        if command == "preflight" {
            println!(
                "{}",
                store
                    .preflight()
                    .await
                    .map_err(|_| "unrecognized installation")?
            );
            return Ok(());
        }
        store.migrate().await.map_err(|_| "migration failed")?;
    }
    let installed = store
        .installed()
        .await
        .map_err(|_| "run init before serving")?;
    if command == "init" {
        if installed {
            println!("already initialized");
            return Ok(());
        }
        return bootstrap::initialize(&store).await;
    }
    if !installed {
        return Err("run init before serving");
    }
    let deployment = match config.integrations {
        Some(config) => Deployment::Integration(Box::new(config)),
        #[cfg(feature = "fixtures")]
        None => {
            let address = match config.model {
                Some(address) => address,
                None => adapters::model().await?,
            };
            Deployment::Fixtures {
                models: providers::simulated::SimulatedConnector::local(address)?,
                rail: Box::new(payments::simulated::Simulated::new(
                    &store
                        .rail_material()
                        .await
                        .map_err(|_| "run init before serving")?,
                )),
            }
        }
        #[cfg(not(feature = "fixtures"))]
        None => return Err("integration configuration required"),
    };
    let origin = match &deployment {
        Deployment::Integration(config) => config.origin.clone(),
        #[cfg(feature = "fixtures")]
        Deployment::Fixtures { .. } => format!("http://{}", config.listen),
    };
    let app = Arc::new(Application {
        store,
        waiting,
        deployment,
        origin,
        shutdown: CancellationToken::new(),
        rejections: Default::default(),
        tasks: TaskTracker::new(),
        inflating: tokio::sync::Semaphore::new(32),
        downloads: tokio::sync::Semaphore::new(4),
        login_budget: Arc::new(tokio::sync::Semaphore::new(4)),
        moderation: http::moderation::queue(),
        lanes: Default::default(),
        admission: Arc::new(tokio::sync::Semaphore::new(2048)),
    });
    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|_| "listen failed")?;
    workers::serve(app, listener).await
}
