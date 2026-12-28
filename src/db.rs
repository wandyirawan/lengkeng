//! DB primitif: inisialisasi pool sqlx + modul query bertipe.
//! Aturan: `db` tidak boleh `use crate::api`/`crate::domain`.

pub mod catalog;
pub mod outbox;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

pub async fn connect(url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new().max_connections(5).connect(url).await?;
    Ok(pool)
}

pub fn connect_lazy(url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new().max_connections(5).connect_lazy(url)?;
    Ok(pool)
}
