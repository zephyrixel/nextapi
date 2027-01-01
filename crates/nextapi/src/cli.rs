mod releases;

use crate::{composition, http};

pub async fn run() -> Result<(), &'static str> {
    let mut args = std::env::args().skip(1);
    let command = args
        .next()
        .ok_or("expected version, releases, preflight, init, serve or export-contract")?;
    if matches!(command.as_str(), "profit-preview" | "cleanup-ingress") {
        return maintenance(&command, args.collect()).await;
    }
    if command == "releases" {
        return releases::check(args.collect());
    }
    if args.next().is_some() {
        return Err("unexpected arguments");
    }
    match command.as_str() {
        "version" => return releases::version(),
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
    composition::run(&command).await
}

async fn maintenance(command: &str, args: Vec<String>) -> Result<(), &'static str> {
    let (account_reports, telemetry) = composition::maintenance().await?;
    match (command, args.as_slice()) {
        ("profit-preview", [id]) => {
            let group = id
                .parse::<i64>()
                .ok()
                .and_then(|id| id.try_into().ok())
                .ok_or("invalid group")?;
            let report = account_reports
                .cost_report(group)
                .await
                .map_err(|_| "cost report unavailable")?;
            println!("{}", serde_json::Value::Array(report));
        }
        ("cleanup-ingress", [] | [_]) if args.first().is_none_or(|s| s == "--apply") => {
            let apply = !args.is_empty();
            let buckets = telemetry
                .expired_ingress(apply)
                .await
                .map_err(|_| "cleanup unavailable")?;
            println!("{}", serde_json::json!({"applied":apply,"buckets":buckets}));
        }
        _ => return Err("expected profit-preview GROUP or cleanup-ingress [--apply]"),
    }
    Ok(())
}
