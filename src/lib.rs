//! Lengkeng — kamar master Rumman (lite).
//!
//! Satu sumber kebenaran internal untuk produk, varian, SKU, kategori,
//! unit of measure, dan lokasi. Dibangun di atas kit
//! [pomace](https://github.com/wandyirawan/pomace) mengikuti pola salak:
//! `api/` → `domain/` → `db/`, config fail-fast, migrasi lewat `sqlx migrate`.
//!
//! Kontrak ekosistem (JWT, event) ada di `AGENTS.md`.

pub mod api;
pub mod cli;
pub mod config;
pub mod console;
pub mod db;
pub mod domain;
pub mod events;
pub mod startup;
pub mod state;
