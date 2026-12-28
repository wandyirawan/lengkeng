//! Query tabel `event_outbox` — transactional outbox pola salak.
//! `enqueue` dipanggil domain di transaksi yang sama dengan mutasi master.

use serde_json::Value;
use sqlx::PgExecutor;
use uuid::Uuid;

#[derive(Debug)]
pub struct OutboxRow {
    pub id: Uuid,
    pub event_id: Uuid,
    pub topic: String,
    pub payload: Value,
}

pub async fn enqueue(
    exec: impl PgExecutor<'_>,
    topic: &str,
    event_id: Uuid,
    payload: &Value,
) -> Result<Uuid, sqlx::Error> {
    let row = sqlx::query!(
        r#"
        INSERT INTO event_outbox (topic, event_id, payload)
        VALUES ($1, $2, $3)
        RETURNING id
        "#,
        topic,
        event_id,
        payload,
    )
    .fetch_one(exec)
    .await?;
    Ok(row.id)
}

pub async fn poll(pool: &sqlx::PgPool, limit: i64) -> Result<Vec<OutboxRow>, sqlx::Error> {
    sqlx::query_as!(
        OutboxRow,
        r#"
        SELECT id, event_id, topic, payload AS "payload: serde_json::Value"
        FROM event_outbox
        WHERE published_at IS NULL
        ORDER BY created_at, id
        LIMIT $1
        "#,
        limit,
    )
    .fetch_all(pool)
    .await
}

pub async fn mark_published(pool: &sqlx::PgPool, ids: &[Uuid]) -> Result<u64, sqlx::Error> {
    let res = sqlx::query!(
        r#"
        UPDATE event_outbox
        SET published_at = now()
        WHERE id = ANY($1) AND published_at IS NULL
        "#,
        ids as &[Uuid],
    )
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

#[allow(dead_code)]
pub async fn count_unpublished(pool: &sqlx::PgPool) -> Result<i64, sqlx::Error> {
    let (n,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM event_outbox WHERE published_at IS NULL")
            .fetch_one(pool)
            .await?;
    Ok(n)
}
