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
    ProfitPreview(i64),
    CleanupIngress { apply: bool },
}

impl Command {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, &'static str> {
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
            "releases" => return Ok(Self::Releases(args.collect())),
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
                .filter(|id| *id > 0)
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
