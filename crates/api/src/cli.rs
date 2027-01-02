mod installation;
mod releases;

use core_types::GroupId;
pub use installation::{initialization, local_users, preflight};
pub use releases::{release, releases};
use std::process::ExitCode;

pub const DATABASE_MISSING: &str = "missing database";
pub const DATABASE_UNAVAILABLE: &str = "database unavailable";
pub const WAIT_UNAVAILABLE: &str = "wait service unavailable";
pub const MIGRATION_FAILED: &str = "migration failed";
pub const UNKNOWN_INSTALLATION: &str = "unrecognized installation";
pub const INCOMPATIBLE: &str = "incompatible installation";
pub const INIT_REQUIRED: &str = "run init before serving";
pub const INIT_FAILED: &str = "initialization failed";
pub const LISTEN_FAILED: &str = "listen failed";
pub const SIGNAL_FAILED: &str = "signal registration failed";
pub const SERVER_FAILED: &str = "server failed";

pub fn exit(result: Result<(), &'static str>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

pub enum Command {
    Version,
    ExportContract,
    Releases(Vec<String>),
    Process(Process),
    Maintenance(Maintenance, Vec<String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Process {
    Preflight,
    Init,
    Serve,
}

pub enum Maintenance {
    ProfitPreview,
    CleanupIngress,
}

pub enum MaintenanceAction {
    ProfitPreview(GroupId),
    CleanupIngress { apply: bool },
}

impl Command {
    pub fn read() -> Result<Self, &'static str> {
        let mut args = std::env::args().skip(1);
        let command = args
            .next()
            .ok_or("expected version, releases, preflight, init, serve or export-contract")?;
        match command.as_str() {
            "profit-preview" => {
                return Ok(Self::Maintenance(
                    Maintenance::ProfitPreview,
                    args.collect(),
                ));
            }
            "cleanup-ingress" => {
                return Ok(Self::Maintenance(
                    Maintenance::CleanupIngress,
                    args.collect(),
                ));
            }
            "releases" => {
                let paths: Vec<_> = args.collect();
                if paths.is_empty() {
                    return Err("expected at least one trusted release binary");
                }
                return Ok(Self::Releases(paths));
            }
            _ => {}
        }
        if args.next().is_some() {
            return Err("unexpected arguments");
        }
        match command.as_str() {
            "version" => Ok(Self::Version),
            "export-contract" => Ok(Self::ExportContract),
            "preflight" => Ok(Self::Process(Process::Preflight)),
            "init" => Ok(Self::Process(Process::Init)),
            "serve" => Ok(Self::Process(Process::Serve)),
            _ => Err("unrecognized command"),
        }
    }
}

impl Maintenance {
    /// The deployment checks installation before interpreting maintenance operands.
    pub fn action(self, args: &[String]) -> Result<MaintenanceAction, &'static str> {
        match (self, args) {
            (Self::ProfitPreview, [id]) => id
                .parse::<i64>()
                .ok()
                .and_then(|id| GroupId::try_from(id).ok())
                .map(MaintenanceAction::ProfitPreview)
                .ok_or("invalid group"),
            (Self::CleanupIngress, []) => Ok(MaintenanceAction::CleanupIngress { apply: false }),
            (Self::CleanupIngress, [flag]) if flag == "--apply" => {
                Ok(MaintenanceAction::CleanupIngress { apply: true })
            }
            _ => Err("expected profit-preview GROUP or cleanup-ingress [--apply]"),
        }
    }
}

pub fn print_json(value: &impl serde::Serialize) -> Result<(), &'static str> {
    println!(
        "{}",
        serde_json::to_string(value).map_err(|_| "JSON export failed")?
    );
    Ok(())
}

pub fn profit_preview<E>(rows: Result<Vec<serde_json::Value>, E>) -> Result<(), &'static str> {
    print_json(&rows.map_err(|_| "cost report unavailable")?)
}

pub fn cleanup_ingress<E>(apply: bool, result: Result<i64, E>) -> Result<(), &'static str> {
    let buckets = result.map_err(|_| "cleanup unavailable")?;
    print_json(&serde_json::json!({"applied": apply, "buckets": buckets}))
}

pub fn ready(integration: bool) {
    println!(
        "{}",
        if integration {
            "integration ready"
        } else {
            "simulation ready"
        }
    );
}

pub fn print_preflight(state: application::installation::Installation) {
    println!("{}", preflight(state));
}
