use anyhow::Context;
use clap::{Parser, Subcommand};

use crate::config::Config;

/// Lengkeng — master lite Rumman (produk/varian/SKU/kategori/UoM/lokasi).
#[derive(Parser, Debug)]
#[command(name = "lengkeng", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Jalankan server HTTP (axum di atas pomace boot).
    Serve,
    /// Terapkan migrasi database yang tertanam di binary (`sqlx::migrate!`).
    Migrate,
}

/// Subcommand `migrate`: buka pool, jalankan migrasi tertanam, tutup.
pub async fn run_migrate() -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let pool = crate::db::connect(&cfg.database_url).await?;

    let migrator = sqlx::migrate!("./migrations");
    tracing::info!(jumlah = migrator.migrations.len(), "menjalankan migrasi");
    migrator
        .run(&pool)
        .await
        .context("migrasi database gagal")?;

    pool.close().await;
    tracing::info!("migrasi selesai");
    Ok(())
}
