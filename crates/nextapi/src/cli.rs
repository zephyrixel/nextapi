use crate::{config::Config, *};
use tokio::net::TcpListener;

pub async fn run() -> Result<(), &'static str> {
    let mut args = std::env::args().skip(1);
    let command = args
        .next()
        .ok_or("expected init, serve or export-contract")?;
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
        "init" | "serve" => {}
        _ => return Err("unrecognized command"),
    }
    let config = Config::load()?;
    let store = PgStore::connect(&config.database)
        .await
        .map_err(|_| "database unavailable")?;
    if command == "init" {
        return bootstrap::initialize(&store).await;
    }
    let waiting = RedisWaitRoom::connect(&config.redis)
        .await
        .map_err(|_| "wait service unavailable")?;
    let rail = Simulated::new(
        &store
            .rail_material()
            .await
            .map_err(|_| "run init before serving")?,
    );
    let address = match config.model {
        Some(address) => address,
        None => adapters::model().await?,
    };
    let models = SimulatedConnector::local(address).map_err(|_| "model unavailable")?;
    let app = Arc::new(Application {
        store,
        waiting,
        rail,
        models,
        origin: config
            .integrations
            .as_ref()
            .map_or_else(|| format!("http://{}", config.listen), |i| i.origin.clone()),
        integrations: config.integrations,
        shutdown: CancellationToken::new(),
        tasks: TaskTracker::new(),
        login_budget: tokio::sync::Semaphore::new(4),
        lanes: Default::default(),
        admission: Arc::new(tokio::sync::Semaphore::new(2048)),
    });
    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|_| "listen failed")?;
    workers::serve(app, listener).await
}
