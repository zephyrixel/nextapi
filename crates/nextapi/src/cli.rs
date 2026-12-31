use crate::{config::Config, *};
use storage::pg::identity::Installation;
use tokio::net::TcpListener;

pub async fn run() -> Result<(), &'static str> {
    let mut args = std::env::args().skip(1);
    let command = args
        .next()
        .ok_or("expected version, preflight, init, serve or export-contract")?;
    if matches!(command.as_str(), "profit-preview" | "cleanup-ingress") {
        return maintenance(&command, args.collect()).await;
    }
    if args.next().is_some() {
        return Err("unexpected arguments");
    }
    match command.as_str() {
        "version" => {
            let latest = storage::pg::MIGRATIONS
                .iter()
                .next_back()
                .ok_or("no migrations")?;
            println!(
                "{}",
                serde_json::json!({
                    "version": env!("CARGO_PKG_VERSION"),
                    "schema": latest.version,
                    "embedded_web": cfg!(feature = "embed-web"),
                })
            );
            return Ok(());
        }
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
    }
    if command == "init" {
        store.migrate().await.map_err(|_| "migration failed")?;
    }
    let state = store
        .preflight()
        .await
        .map_err(|_| "unrecognized installation")?;
    if command == "preflight" {
        let status = match state {
            Installation::Empty => "empty",
            Installation::NeedsInit => "init required",
            Installation::Ready => "initialized",
            Installation::Incompatible => "incompatible schema",
        };
        println!("{status}");
        return Ok(());
    }
    if matches!(state, Installation::Incompatible) {
        return Err("incompatible schema");
    }
    let installed = matches!(state, Installation::Ready);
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

async fn maintenance(command: &str, args: Vec<String>) -> Result<(), &'static str> {
    let database = std::env::var("NEXTAPI_DATABASE").map_err(|_| "missing database")?;
    let store = PgStore::connect(&database)
        .await
        .map_err(|_| "database unavailable")?;
    if !matches!(store.preflight().await, Ok(Installation::Ready)) {
        return Err("incompatible installation");
    }
    match (command, args.as_slice()) {
        ("profit-preview", [id]) => {
            let group = id
                .parse::<i64>()
                .ok()
                .filter(|id| *id > 0)
                .ok_or("invalid group")?;
            let report = store
                .cost_report(group)
                .await
                .map_err(|_| "cost report unavailable")?;
            println!("{}", serde_json::Value::Array(report));
        }
        ("cleanup-ingress", [] | [_]) if args.first().is_none_or(|s| s == "--apply") => {
            let apply = !args.is_empty();
            let buckets = store
                .expired_ingress(apply)
                .await
                .map_err(|_| "cleanup unavailable")?;
            println!("{}", serde_json::json!({"applied":apply,"buckets":buckets}));
        }
        _ => return Err("expected profit-preview GROUP or cleanup-ingress [--apply]"),
    }
    Ok(())
}
