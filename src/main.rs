use clap::Parser;

use lengkeng::cli::{Cli, Command};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    match &cli.command {
        Some(Command::Migrate) => lengkeng::cli::run_migrate().await,
        Some(Command::Serve) | None => lengkeng::startup::run().await,
    }
}
