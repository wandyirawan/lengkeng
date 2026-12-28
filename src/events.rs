//! Event emission lengkeng — envelope v0 pomace (`pomace::events`),
//! transactional outbox pola salak: baris outbox ditulis di transaksi yang
//! sama dengan mutasi master; worker mem-poll lalu publish ke NATS dengan
//! header `Nats-Msg-Id: <event_id>`. `NATS_URL` tidak diset = worker mati
//! + warning boot, baris tetap di outbox.

use serde::Serialize;
use serde_json::Value;
use sqlx::PgExecutor;
use uuid::Uuid;

use crate::db::catalog::{Product, ProductVariant};
use crate::db::outbox;

pub const TOPIC_PRODUCT_CREATED: &str = "rumman.catalog.product.created";
pub const TOPIC_PRODUCT_UPDATED: &str = "rumman.catalog.product.updated";
pub const TOPIC_PRODUCT_ARCHIVED: &str = "rumman.catalog.product.archived";
pub const TOPIC_VARIANT_CREATED: &str = "rumman.catalog.variant.created";
pub const PRODUCER: &str = "lengkeng";

#[derive(Debug, Serialize)]
pub struct ProductEvent {
    pub product_id: Uuid,
    pub slug: String,
    pub name: String,
    pub status: String,
    pub category_id: Option<Uuid>,
}

#[derive(Debug, Serialize)]
pub struct VariantEvent {
    pub variant_id: Uuid,
    pub product_id: Uuid,
    pub sku: String,
    pub status: String,
    pub option_values: Value,
    pub base_unit_id: Option<Uuid>,
}

fn product_envelope(
    event_id: Uuid,
    occurred_at: time::OffsetDateTime,
    p: &Product,
) -> pomace::events::Envelope<ProductEvent> {
    pomace::events::Envelope {
        event_id,
        occurred_at,
        producer: PRODUCER.to_string(),
        data: ProductEvent {
            product_id: p.id,
            slug: p.slug.clone(),
            name: p.name.clone(),
            status: p.status.clone(),
            category_id: p.category_id,
        },
    }
}

pub async fn enqueue_product_created(
    exec: impl PgExecutor<'_>,
    p: &Product,
) -> Result<Uuid, sqlx::Error> {
    let env = product_envelope(p.id, p.created_at, p);
    let payload = serde_json::to_value(&env).expect("envelope selalu bisa diserialisasi");
    outbox::enqueue(exec, TOPIC_PRODUCT_CREATED, env.event_id, &payload).await
}

pub async fn enqueue_product_updated(
    exec: impl PgExecutor<'_>,
    p: &Product,
) -> Result<Uuid, sqlx::Error> {
    let topic = if p.status == "archived" {
        TOPIC_PRODUCT_ARCHIVED
    } else {
        TOPIC_PRODUCT_UPDATED
    };
    let env = product_envelope(Uuid::now_v7(), p.updated_at, p);
    let payload = serde_json::to_value(&env).expect("envelope selalu bisa diserialisasi");
    outbox::enqueue(exec, topic, env.event_id, &payload).await
}

pub async fn enqueue_variant_created(
    exec: impl PgExecutor<'_>,
    v: &ProductVariant,
) -> Result<Uuid, sqlx::Error> {
    let env = pomace::events::Envelope {
        event_id: v.id,
        occurred_at: v.created_at,
        producer: PRODUCER.to_string(),
        data: VariantEvent {
            variant_id: v.id,
            product_id: v.product_id,
            sku: v.sku.clone(),
            status: v.status.clone(),
            option_values: v.option_values.clone(),
            base_unit_id: v.base_unit_id,
        },
    };
    let payload = serde_json::to_value(&env).expect("envelope selalu bisa diserialisasi");
    outbox::enqueue(exec, TOPIC_VARIANT_CREATED, env.event_id, &payload).await
}

// ---------------------------------------------------------------- worker

use async_nats::client::Client;

pub async fn publish_pending(pool: &sqlx::PgPool, client: &Client) -> anyhow::Result<usize> {
    let rows = outbox::poll(pool, 100).await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let mut done = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut headers = async_nats::HeaderMap::new();
        let (name, value) = pomace::events::msg_id_header(row.event_id);
        headers.insert(name, value);
        let bytes = serde_json::to_vec(&row.payload)?;
        client
            .publish_with_headers(row.topic.clone(), headers, bytes.into())
            .await?;
        done.push(row.id);
    }
    client.flush().await?;
    outbox::mark_published(pool, &done).await?;
    Ok(rows.len())
}

async fn sleep_or_shutdown(
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
    dur: std::time::Duration,
) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(dur) => true,
        _ = shutdown.changed() => false,
    }
}

fn is_shutdown(shutdown: &tokio::sync::watch::Receiver<bool>) -> bool {
    *shutdown.borrow()
}

async fn connected_loop(
    pool: &sqlx::PgPool,
    client: &Client,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
) {
    let interval = std::time::Duration::from_secs(1);
    loop {
        if is_shutdown(shutdown) {
            return;
        }
        match publish_pending(pool, client).await {
            Ok(n) => {
                if n > 0 {
                    tracing::debug!(terkirim = n, "event outbox terpublish");
                    continue;
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "publish outbox gagal, event tetap di outbox");
            }
        }
        if !sleep_or_shutdown(shutdown, interval).await {
            return;
        }
    }
}

pub async fn run_worker(
    pool: sqlx::PgPool,
    nats_url: String,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let reconnect = std::time::Duration::from_secs(2);
    loop {
        if is_shutdown(&shutdown) {
            break;
        }
        match async_nats::connect(&nats_url).await {
            Ok(client) => {
                tracing::info!(nats_url = %nats_url, "outbox worker terhubung ke NATS");
                connected_loop(&pool, &client, &mut shutdown).await;
                tracing::warn!("koneksi NATS hilang, outbox worker reconnect");
            }
            Err(e) => {
                tracing::warn!(error = %e, %nats_url, "gagal konek NATS, ulang nanti");
            }
        }
        if !sleep_or_shutdown(&mut shutdown, reconnect).await {
            break;
        }
    }
    tracing::info!("outbox worker berhenti");
}

pub struct WorkerHandle {
    shutdown: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl WorkerHandle {
    pub fn stop(&self) {
        let _ = self.shutdown.send(true);
    }
    pub async fn join(self) {
        let _ = self.task.await;
    }
}

pub fn spawn(pool: sqlx::PgPool, nats_url: String) -> WorkerHandle {
    let (tx, rx) = tokio::sync::watch::channel(false);
    let task = tokio::spawn(run_worker(pool, nats_url, rx));
    WorkerHandle { shutdown: tx, task }
}
