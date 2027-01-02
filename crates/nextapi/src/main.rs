mod composition;
mod config;
mod lifecycle;

use api::cli::{self, Command};

#[tokio::main]
async fn main() -> std::process::ExitCode {
    cli::exit(run().await)
}

async fn run() -> Result<(), &'static str> {
    let release = || {
        cli::release(
            env!("CARGO_PKG_VERSION"),
            storage::schema_version(),
            cfg!(feature = "embed-web"),
        )
    };
    match Command::read()? {
        Command::Version => cli::print_json(&release()?),
        Command::ExportContract => cli::print_json(&api::contract::export()),
        Command::Releases(paths) => {
            cli::releases(release()?, paths.into_iter().map(runtime::releases::check))
        }
        Command::Process(mode) => composition::run(mode).await,
        Command::Maintenance(command, args) => composition::maintenance(command, args).await,
    }
}
