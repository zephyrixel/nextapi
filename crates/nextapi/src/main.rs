mod bootstrap;
mod composition;
mod config;
mod http;
mod integrations;
mod lifecycle;
mod mail;

use composition::{Services, substate};

#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(problem) = run().await {
        eprintln!("{problem}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

pub(crate) use runtime::{invoke, moderation, routing};

async fn run() -> Result<(), &'static str> {
    use api::cli::{Command, print_json};
    match Command::parse(std::env::args().skip(1))? {
        Command::Version => print_json(&release()?),
        Command::ExportContract => print_json(&http::contract()),
        Command::Releases(paths) => {
            if paths.is_empty() {
                return Err("expected at least one trusted release binary");
            }
            print_json(&runtime::releases::check(release()?, paths)?)
        }
        Command::Process(mode) => composition::run(mode).await,
        Command::Maintenance(command, args) => {
            print_json(&composition::maintenance(command, args).await?)
        }
    }
}

fn release() -> Result<runtime::releases::Release, &'static str> {
    runtime::releases::Release::new(
        env!("CARGO_PKG_VERSION"),
        storage::schema_version().ok_or("no migrations")?,
        cfg!(feature = "embed-web"),
    )
}
