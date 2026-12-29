pub enum Command {
    Serve,
    Initialize,
    Migrate,
    Preview {
        revision: u64,
    },
    Reconcile {
        period: core_types::Period,
    },
    Recover {
        operation: u64,
    },
    Import {
        run: storage::migration::MigrationRun,
        batch: storage::migration::Batch,
    },
}

pub enum CommandError {
    InvalidInput,
    Denied,
    Dependency,
    Conflict,
}

pub async fn execute(
    _command: Command,
    _config: crate::config::Config,
) -> Result<(), CommandError> {
    todo!()
}
