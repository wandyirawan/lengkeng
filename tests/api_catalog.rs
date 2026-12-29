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
        .oneshot(
            builder
                .body(Body::from(bytes.unwrap_or_default()))
                .unwrap_or_else(|e| panic!("uri tidak valid {uri:?}: {e}")),
        )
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

/// Tiket #3: list terbatas dengan q/status/category_id/limit/offset +
/// lookup varian by-SKU.
#[sqlx::test]
async fn list_filter_paging_dan_by_sku(pool: PgPool) {
    // Seed: 2 kategori, 2 UoM, 1 lokasi, 3 produk (nama urut abjad:
    // Kaos Polos < Kemeja Pria < Sepatu Lari), 1 varian.
    let (s, cat_pakaian) = call(
        &pool,
        Method::POST,
        "/categories",
        Some(json!({"slug":"pakaian","name":"Pakaian"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{cat_pakaian}");
    let (s, cat_elektronik) = call(
        &pool,
        Method::POST,
        "/categories",
        Some(json!({"slug":"elektronik","name":"Elektronik"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{cat_elektronik}");
    let (s, unit_pcs) = call(
        &pool,
        Method::POST,
        "/units-of-measure",
        Some(json!({"code":"pcs","name":"Pieces"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{unit_pcs}");
    let (s, _) = call(
        &pool,
        Method::POST,
        "/units-of-measure",
        Some(json!({"code":"kg","name":"Kilogram"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &pool,
        Method::POST,
        "/locations",
        Some(json!({"code":"gudang-jkt","name":"Gudang Jakarta"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    // Insert Sepatu dulu supaya ORDER BY terbukti, bukan urutan insert.
    let mut ids = Vec::new();
    for (name, slug, cat, status) in [
        ("Sepatu Lari", "sepatu-lari", &cat_elektronik, "active"),
        ("Kaos Polos", "kaos-polos", &cat_pakaian, "active"),
        ("Kemeja Pria", "kemeja-pria", &cat_pakaian, "draft"),
    ] {
        let (s, p) = call(
            &pool,
            Method::POST,
            "/products",
            Some(json!({"name":name,"slug":slug,"category_id":cat["id"],"status":status})),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED, "{p}");
        ids.push((slug.to_string(), p["id"].as_str().unwrap().to_string()));
    }
    let kaos_id = ids
        .iter()
        .find(|(slug, _)| slug == "kaos-polos")
        .unwrap()
        .1
        .clone();
    let (s, created_variant) = call(
        &pool,
        Method::POST,
        &format!("/products/{kaos_id}/variants"),
        Some(json!({"sku":"kaos-polos-merah-l","status":"active"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{created_variant}");

    let names = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_string())
            .collect()
    };

    // Tanpa query: semua produk, urut nama deterministik.
    let (s, all) = call(&pool, Method::GET, "/products", None).await;
    assert_eq!(s, StatusCode::OK, "{all}");
    assert_eq!(names(&all), ["Kaos Polos", "Kemeja Pria", "Sepatu Lari"]);

    // q: cocok nama (case-insensitive) maupun slug.
    let (s, v) = call(&pool, Method::GET, "/products?q=SEPATU", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(names(&v), ["Sepatu Lari"]);
    let (_, v) = call(&pool, Method::GET, "/products?q=kemeja-pria", None).await;
    assert_eq!(names(&v), ["Kemeja Pria"]);
    // `%` dicari harfiah (escaped), bukan wildcard: tidak ada yang cocok.
    let (_, v) = call(&pool, Method::GET, "/products?q=%25", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v.as_array().unwrap().len(), 0);

    // status + category_id.
    let (_, v) = call(&pool, Method::GET, "/products?status=active", None).await;
    assert_eq!(names(&v), ["Kaos Polos", "Sepatu Lari"]);
    let (_, v) = call(&pool, Method::GET, "/products?status=draft", None).await;
    assert_eq!(names(&v), ["Kemeja Pria"]);
    let (s, v) = call(&pool, Method::GET, "/products?status=heran", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["detail"].is_string());
    let cat_uri = format!(
        "/products?category_id={}",
        cat_pakaian["id"].as_str().unwrap()
    );
    let (_, v) = call(&pool, Method::GET, &cat_uri, None).await;
    assert_eq!(names(&v), ["Kaos Polos", "Kemeja Pria"]);
    let (s, v) = call(&pool, Method::GET, "/products?category_id=bukan-uuid", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");

    // Pagination stabil: halaman 1+2 menyusun daftar penuh tanpa celah.
    let (s, page1) = call(&pool, Method::GET, "/products?limit=2", None).await;
    assert_eq!(s, StatusCode::OK, "{page1}");
    assert_eq!(names(&page1), ["Kaos Polos", "Kemeja Pria"]);
    let (_, page2) = call(&pool, Method::GET, "/products?limit=2&offset=2", None).await;
    assert_eq!(names(&page2), ["Sepatu Lari"]);
    let (_, mid) = call(&pool, Method::GET, "/products?limit=1&offset=1", None).await;
    assert_eq!(names(&mid), ["Kemeja Pria"]);

    // Batas keras: di luar rentang = 400 detail, bukan clamp/unbounded.
    for uri in [
        "/products?limit=0",
        "/products?limit=201",
        "/products?limit=-1",
        "/products?limit=banyak",
        "/products?offset=-1",
        "/products?offset=dua",
    ] {
        let (s, v) = call(&pool, Method::GET, uri, None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{uri}: {v}");
        assert!(v["detail"].is_string(), "{uri}: {v}");
    }

    // List lain: q atas name/code/slug + paging yang sama.
    let (s, v) = call(&pool, Method::GET, "/categories?q=paka", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(names(&v), ["Pakaian"]);
    let (_, v) = call(&pool, Method::GET, "/units-of-measure?q=PC", None).await;
    assert_eq!(names(&v), ["Pieces"]);
    let (_, v) = call(&pool, Method::GET, "/locations?q=gudang", None).await;
    assert_eq!(names(&v), ["Gudang Jakarta"]);
    let (_, v) = call(&pool, Method::GET, "/categories?limit=1&offset=1", None).await;
    assert_eq!(names(&v), ["Pakaian"]);

    // By-SKU: ketemu (termasuk kapital, dinormalisasi), induk ringkas ikut.
    let (s, got) = call(
        &pool,
        Method::GET,
        "/variants/by-sku/kaos-polos-merah-l",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{got}");
    assert_eq!(got["sku"], "kaos-polos-merah-l");
    assert_eq!(got["id"], created_variant["id"]);
    assert_eq!(got["product"]["id"], kaos_id);
    assert_eq!(got["product"]["slug"], "kaos-polos");
    assert_eq!(got["product"]["name"], "Kaos Polos");
    let (s, got) = call(
        &pool,
        Method::GET,
        "/variants/by-sku/KAOS-POLOS-MERAH-L",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{got}");
    assert_eq!(got["sku"], "kaos-polos-merah-l");

    // Tidak ada = 404; bukan slug = 400; dua-duanya bentuk {"detail": …}.
    let (s, err) = call(&pool, Method::GET, "/variants/by-sku/tidak-ada", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{err}");
    assert_eq!(err["detail"], "variant not found");
    let (s, err) = call(&pool, Method::GET, "/variants/by-sku/kaos%20merah!", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{err}");
    assert!(err["detail"].is_string());
    let (s, err) = call(&pool, Method::GET, "/variants/by-sku/-salah", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{err}");
}
