use crate::config::Config;
pub enum InstallState {
    Uninitialized,
    Initializing,
    Installed { revision: u64 },
}

pub enum InitError {
    Contended,
    Database,
    Redis,
    MigrationMismatch,
    ObjectStore,
    AlreadyInstalled,
}

pub async fn initialize(_config: &Config) -> Result<InstallState, InitError> {
    todo!()
}
