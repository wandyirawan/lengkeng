//! Test integrasi master + SKU immutability + outbox satu tx
//! (#[sqlx::test] terhadap Postgres nyata, pola salak).

use lengkeng::domain::catalog::{self as dom, DomainError, ProductUpdate};
use lengkeng::events::{
    PRODUCER, TOPIC_PRODUCT_ARCHIVED, TOPIC_PRODUCT_CREATED, TOPIC_PRODUCT_UPDATED,
    TOPIC_VARIANT_CREATED,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn outbox(pool: &PgPool) -> Vec<(Uuid, String, Value)> {
    sqlx::query_as("SELECT event_id, topic, payload FROM event_outbox ORDER BY created_at, id")
        .fetch_all(pool)
        .await
        .expect("query outbox")
}

async fn seed_product(pool: &PgPool) -> lengkeng::db::catalog::Product {
    dom::create_product(pool, "Kaos Polos", "Kaos-Polos", None, Some("active"))
        .await
        .unwrap()
}

#[sqlx::test]
async fn buat_produk_dan_varian_via_domain(pool: PgPool) {
    let unit = dom::create_unit(&pool, "pcs", "Pieces").await.unwrap();
    let cat = dom::create_category(&pool, "pakaian", "Pakaian")
        .await
        .unwrap();
    let product = dom::create_product(&pool, "Kaos Polos", "kaos-polos", Some(cat.id), None)
        .await
        .unwrap();
    assert_eq!(product.status, "draft");

    let v = dom::create_variant(
        &pool,
        product.id,
        "Kaos-Polos-Merah-L",
        &json!({"warna":"merah","ukuran":"L"}),
        Some(unit.id),
        Some("active"),
    )
    .await
    .unwrap();
    assert_eq!(
        v.sku, "kaos-polos-merah-l",
        "sku dinormalisasi slug lowercase"
    );

    let read = dom::get_product(&pool, product.id).await.unwrap().unwrap();
    assert_eq!(read.slug, "kaos-polos");
    let variants = dom::list_variants(&pool, product.id).await.unwrap();
    assert_eq!(variants.len(), 1);
    assert_eq!(variants[0].option_values["warna"], "merah");

    // Tiga event di outbox, envelope v0 pomace.
    let rows = outbox(&pool).await;
    let topics: Vec<&str> = rows.iter().map(|r| r.1.as_str()).collect();
    assert_eq!(topics, vec![TOPIC_PRODUCT_CREATED, TOPIC_VARIANT_CREATED]);
    let (event_id, _, payload) = &rows[1];
    assert_eq!(*event_id, v.id);
    assert_eq!(payload["producer"], PRODUCER);
    assert!(payload["event_id"].is_string() && payload["occurred_at"].is_string());
    assert_eq!(payload["data"]["sku"], "kaos-polos-merah-l");
    assert_eq!(payload["data"]["product_id"], product.id.to_string());
}

#[sqlx::test]
async fn sku_duplikat_ditolak_dan_tanpa_outbox_baru(pool: PgPool) {
    let p = seed_product(&pool).await;
    dom::create_variant(&pool, p.id, "kaos-polos-merah-l", &json!({}), None, None)
        .await
        .unwrap();
    let sebelum = outbox(&pool).await.len();

    let err = dom::create_variant(&pool, p.id, "Kaos-Polos-Merah-L", &json!({}), None, None)
        .await
        .unwrap_err();
    assert!(matches!(err, DomainError::DuplicateSku(_)), "dapat {err:?}");
    assert_eq!(
        outbox(&pool).await.len(),
        sebelum,
        "gagal = rollback, tidak ada event baru"
    );
    assert_eq!(dom::list_variants(&pool, p.id).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn sku_immutable_di_level_db(pool: PgPool) {
    let p = seed_product(&pool).await;
    let v = dom::create_variant(&pool, p.id, "kaos-polos-merah-l", &json!({}), None, None)
        .await
        .unwrap();

    let err = sqlx::query("UPDATE product_variants SET sku = 'sku-baru' WHERE id = $1")
        .bind(v.id)
        .execute(&pool)
        .await
        .expect_err("update sku harus ditolak trigger");
    assert_eq!(
        err.as_database_error().unwrap().code().as_deref(),
        Some("LK001")
    );

    // Update kolom lain tetap boleh, sku tidak berubah.
    sqlx::query("UPDATE product_variants SET status = 'active' WHERE id = $1")
        .bind(v.id)
        .execute(&pool)
        .await
        .unwrap();
    let rows = dom::list_variants(&pool, p.id).await.unwrap();
    assert_eq!(rows[0].sku, "kaos-polos-merah-l");
    assert_eq!(rows[0].status, "active");
}

#[sqlx::test]
async fn update_produk_menulis_event_updated_dan_archived(pool: PgPool) {
    let p = seed_product(&pool).await;
    dom::update_product(
        &pool,
        p.id,
        &ProductUpdate {
            name: Some("Kaos Polos Baru".into()),
            slug: None,
            category_id: None,
            status: Some("active".into()),
        },
    )
    .await
    .unwrap();
    let archived = dom::update_product(
        &pool,
        p.id,
        &ProductUpdate {
            name: None,
            slug: None,
            category_id: None,
            status: Some("archived".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(archived.status, "archived");

    let rows = outbox(&pool).await;
    let topics: Vec<&str> = rows.iter().map(|r| r.1.as_str()).collect();
    assert_eq!(
        topics,
        vec![
            TOPIC_PRODUCT_CREATED,
            TOPIC_PRODUCT_UPDATED,
            TOPIC_PRODUCT_ARCHIVED
        ]
    );
    // event_id updated/archived != id produk (hindari dedupe tabrakan).
    assert_ne!(rows[1].0, p.id);
    assert_ne!(rows[2].0, rows[1].0);
}

#[sqlx::test]
async fn varian_untuk_produk_hilang_ditolak(pool: PgPool) {
    let err = dom::create_variant(&pool, Uuid::now_v7(), "sku-hantu", &json!({}), None, None)
        .await
        .unwrap_err();
    assert!(matches!(err, DomainError::ProductNotFound), "dapat {err:?}");
    assert!(outbox(&pool).await.is_empty());
}
