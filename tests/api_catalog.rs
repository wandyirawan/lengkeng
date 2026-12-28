//! Test API lewat router nyata (build_app, tanpa IAM = dev terbuka).

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

use lengkeng::startup::build_app;

async fn call(
    pool: &PgPool,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let state = lengkeng::state::AppState::with_pool(pool.clone()).unwrap();
    let app = build_app(state);
    let mut builder = Request::builder().method(method).uri(uri);
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let bytes = body.map(|b| serde_json::to_vec(&b).unwrap());
    let res = app
        .oneshot(builder.body(Body::from(bytes.unwrap_or_default())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let data = res.into_body().collect().await.unwrap().to_bytes();
    let value: Value = if data.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&data).unwrap()
    };
    (status, value)
}

#[sqlx::test]
async fn alur_api_produk_dan_varian(pool: PgPool) {
    let (s, cat) = call(
        &pool,
        Method::POST,
        "/categories",
        Some(json!({"slug":"Pakaian","name":"Pakaian"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{cat}");
    let (s, unit) = call(
        &pool,
        Method::POST,
        "/units-of-measure",
        Some(json!({"code":"pcs","name":"Pieces"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{unit}");
    let (s, loc) = call(
        &pool,
        Method::POST,
        "/locations",
        Some(json!({"code":"gudang-jkt","name":"Gudang Jakarta"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{loc}");

    let (s, p) = call(
        &pool,
        Method::POST,
        "/products",
        Some(json!({
            "name":"Kaos Polos","slug":"kaos-polos","category_id":cat["id"],"status":"active"
        })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{p}");
    let pid = p["id"].as_str().unwrap().to_string();

    let (s, v) = call(&pool, Method::POST, &format!("/products/{pid}/variants"), Some(json!({
        "sku":"Kaos-Polos-Merah-L","option_values":{"warna":"merah"},"base_unit_id":unit["id"],"status":"active"
    }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["sku"], "kaos-polos-merah-l");

    // Duplikat SKU = 409.
    let (s, _) = call(
        &pool,
        Method::POST,
        &format!("/products/{pid}/variants"),
        Some(json!({"sku":"kaos-polos-merah-l"})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // GET produk membawa varian.
    let (s, got) = call(&pool, Method::GET, &format!("/products/{pid}"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(got["variants"].as_array().unwrap().len(), 1);
    assert_eq!(got["variants"][0]["sku"], "kaos-polos-merah-l");

    // PATCH produk tidak bisa menyentuh SKU; arsipkan lewat status.
    let (s, patched) = call(
        &pool,
        Method::PATCH,
        &format!("/products/{pid}"),
        Some(json!({"status":"archived","sku":"tidak-dipakai"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{patched}");
    assert_eq!(patched["status"], "archived");
    let (s, got) = call(&pool, Method::GET, &format!("/products/{pid}"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        got["variants"][0]["sku"], "kaos-polos-merah-l",
        "SKU tetap setelah PATCH produk"
    );

    let (s, _) = call(
        &pool,
        Method::GET,
        "/products/01900000-0000-7000-8000-000000000000",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
