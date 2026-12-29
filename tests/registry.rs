//! Test pomace registry enforcement lewat router nyata (tiket #2):
//! IAM diset → mutasi butuh token dengan scope `lengkeng.master.write`
//! dan `aud` = `lengkeng`; permission kurang 403; route tak terdaftar
//! tertutup 500. Tanpa IAM (dev terbuka) tercakup `api_catalog.rs`.
//!
//! Kunci RSA di file ini KUNCI UJI sekali pakai (sama dengan harness
//! conformance pomace `tests/consumer.rs`), bukan secret: pasangan
//! publiknya dipasang sebagai JWKS mock dan token uji ditandatangani
//! dengannya di memori. Tidak ada network keluar.

use std::sync::{Arc, RwLock};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::{Extension, Router, middleware, routing::get};
use http_body_util::BodyExt;
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use lengkeng::api::MASTER_WRITE_PERMISSION;
use lengkeng::startup::build_app;
use pomace::auth::AuthState;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const TEST_KID: &str = "lengkeng-registry-test-kid";
const EXP_JAUH: u64 = 4_102_444_800;

/// Private key RSA 2048-bit sekali pakai untuk test ini saja (PKCS#1 PEM).
const TEST_PRIVATE_KEY_PEM: &str = "-----BEGIN RSA PRIVATE KEY-----
MIIEpAIBAAKCAQEAzf5bkdAQbHgbjGT1gKpd63ZjJMSvQAkGG4vxw1rAKxMuRIpH
WFi+3ieR7zc80RKRYJrQXF/YHZRl3jh3ldetpMq5vTA9MCjf1XNDpVBzkI+Ka0o0
jZv0WshxPKbexc6pnN7Z1RUUu+HKs5aONTABfU5LkAuj7o2cMv3QQxqHG3509CO+
WTAt+Jk12Rh8hTLxLOo5XW9iWQyKLvd/43M7U3enn/ZVKE1fd0AvIMrsEEL7EZjE
4i0/7KP8vOqN8qr3hQMk2YFBDrmb4ZEkPR7/9UEzpN47gKT6A2W8zDOzY3cjjjO4
C/Qd1tY+isjyVTWg3xR4iNWT0XX1NxleH+1uNwIDAQABAoIBACeenYQdDZufOkU1
gdaebfQE0CrZPY/GbItNzlExmjZuuP5rzi8a2pMl7zagXC0mMhnvjNXHhWyjBzjH
iZCja/1/FFxj89DYe7y1L7STFbcfNJNQMW1vKn9vgAAXZE+NYSgP4LvQEy3TzsXd
1jo6on60WWo6IuyWBg30rWLKrmPGBQCeqGWJAWCT/e0w1q4V6HbbJSG1mHN4tnMg
KI5fwXhm//3o26qxWNKJA93Wr7j3YKKfmaHw9F/yv/WH8qdK1J7Ehgc6ACPOe7pm
Zfm/IHaqNtTRx9/WlxsVdMuJ3Po3v17pyu7Und1ScN1Hk0oMXZE2fWdWtUwdrn2C
mnnTH0ECgYEA/LnIQFrOz0AejcgZJMKwipTnZNF96Mhr02LfHhW2I+zWjTRa2CUS
EyuJd54CfdvbKdxQTT0pII869KuATqUGfWSrE9nQaIztbhQkAccwvkPRJyfCavCg
W5r3rM2ZiatVdH2CrD3FGT9yZQC6bDZtzefa9Tj5ZaqGicxlJhSmKZcCgYEA0KmU
HUv0P9amwh6hO07QqXo5oBHzQkLW5rCqSo8T6tGMey0ZHE7x3nw3RGZwqYPk/f2H
a9qpX6qakWowdpnVYkVdeQyGmECCsErvkwMuNOcFO0fn6PtyAaA/wm7b9HdkCwND
hUiY+nAa/wQL30QOKdE5gBtG2kcgRY5ivOZDNGECgYEAl0C9V77BXYp7ftGOMtEO
hbI+lrlGiOZCmj3nWQMXgoLBmbsGz6vIGI8K8/sudJL7pR8FNGTxU1pFp59o6Cie
LLfuJ7BJqfkGNMZ7ElFbm9PMvoluM0CWSJ0DtHlMdfeD6ncfmORTLRwq48Y+zHr6
1qv4AKG7qZwYbypUMylSlTsCgYBKBn8nTZTfOPV8FIW6lqFsHpJm+TdFoJTAzpf7
T3sPaTvfTwaDhnZEKekpePYrDUGl4dWzK6W+7LVdNUDwMm8DJ/ybPxhY1zoF9O+9
RfmUhwjSGRZrDxlI/mLgRZf+yIRTa9r+Y9zxq+fH5NWZZXlo2HL/wa2HLoiCZJse
zMm2wQKBgQCwFDOZ/ckYP2hAu9WDPC6Z6tIMLSO330OaNqhPD7xs2baXw0L04/Si
JFBGfiJM79ZFKhZr1mn3htBmx6NXzjtoSOfKDPafR0dtoMMr0eBoehfDGyEDDCs7
5w4nqp8dBWbS5V+0FrhVjtTd85pQzVMR8vb1ZZeudlxf8y1yDxJ/cQ==
-----END RSA PRIVATE KEY-----
";

/// Modulus publik pasangan kunci uji di atas (base64url tanpa padding).
const TEST_RSA_N: &str = "zf5bkdAQbHgbjGT1gKpd63ZjJMSvQAkGG4vxw1rAKxMuRIpHWFi-3ieR7zc80RKRYJrQXF_YHZRl3jh3ldetpMq5vTA9MCjf1XNDpVBzkI-Ka0o0jZv0WshxPKbexc6pnN7Z1RUUu-HKs5aONTABfU5LkAuj7o2cMv3QQxqHG3509CO-WTAt-Jk12Rh8hTLxLOo5XW9iWQyKLvd_43M7U3enn_ZVKE1fd0AvIMrsEEL7EZjE4i0_7KP8vOqN8qr3hQMk2YFBDrmb4ZEkPR7_9UEzpN47gKT6A2W8zDOzY3cjjjO4C_Qd1tY-isjyVTWg3xR4iNWT0XX1NxleH-1uNw";

fn auth_state() -> Arc<AuthState> {
    let jwks: JwkSet = serde_json::from_str(&format!(
        r#"{{"keys":[{{"kty":"RSA","kid":"{TEST_KID}","use":"sig","alg":"RS256","n":"{TEST_RSA_N}","e":"AQAB"}}]}}"#
    ))
    .expect("JWKS mock harus valid");
    Arc::new(AuthState {
        jwks: RwLock::new(jwks),
        jwks_url: String::new(),
        issuer: None,
        // Audience bebas di AuthState: penolakan aud-salah di test ini
        // murni keputusan registry `for_app("lengkeng")`.
        audience: None,
        mutating_roles: vec!["admin".to_string()],
    })
}

fn sign(aud: &str, scope: Value) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(TEST_KID.to_string());
    let key = EncodingKey::from_rsa_pem(TEST_PRIVATE_KEY_PEM.as_bytes())
        .expect("kunci uji harus bisa dipakai menandatangani");
    let claims = json!({
        "sub": "u-registry-test",
        "role": ["admin"],
        "scope": scope,
        "aud": aud,
        "exp": EXP_JAUH,
    });
    encode(&header, &claims, &key).expect("token uji harus bisa ditandatangani")
}

async fn call(
    pool: &PgPool,
    method: Method,
    uri: &str,
    body: Option<Value>,
    token: Option<&str>,
) -> (StatusCode, Value) {
    let mut state = lengkeng::state::AppState::with_pool(pool.clone()).unwrap();
    state.auth = Some(auth_state());
    let app = build_app(state);
    let mut builder = Request::builder().method(method).uri(uri);
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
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

/// Permission kurang (scope kosong / scope baca) → 403 dari registry;
/// scope `lengkeng.master.write` + aud lengkeng → lolos ke handler.
#[sqlx::test]
async fn mutasi_permission_kurang_403_scope_benar_lolos(pool: PgPool) {
    let body = json!({"name":"Kaos Polos","slug":"kaos-polos"});

    let tanpa_scope = sign("lengkeng", json!([]));
    let (s, _) = call(
        &pool,
        Method::POST,
        "/products",
        Some(body.clone()),
        Some(&tanpa_scope),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let scope_baca = sign("lengkeng", json!(["lengkeng.master.read"]));
    let (s, _) = call(
        &pool,
        Method::POST,
        "/products",
        Some(body.clone()),
        Some(&scope_baca),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let ok = sign("lengkeng", json!([MASTER_WRITE_PERMISSION]));
    let (s, p) = call(&pool, Method::POST, "/products", Some(body), Some(&ok)).await;
    assert_eq!(s, StatusCode::CREATED, "{p}");
}

/// Tanpa token → 401 di jwt_middleware; token lengkap tapi aud app lain
/// → 403 dari registry (aud bebas di AuthState).
#[sqlx::test]
async fn mutasi_tanpa_token_401_aud_app_lain_403(pool: PgPool) {
    let body = json!({"name":"Kaos Polos","slug":"kaos-polos"});

    let (s, _) = call(&pool, Method::POST, "/products", Some(body.clone()), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let app_lain = sign("salak", json!([MASTER_WRITE_PERMISSION]));
    let (s, _) = call(
        &pool,
        Method::POST,
        "/products",
        Some(body),
        Some(&app_lain),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

/// Route baca tetap publik walau IAM diset: tanpa token lolos.
#[sqlx::test]
async fn baca_publik_tanpa_token_saat_iam_diset(pool: PgPool) {
    let (s, v) = call(&pool, Method::GET, "/products", None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v.is_array());
}

/// Route di router tapi tidak terdaftar di `registry()` lengkeng =
/// tertutup 500 (fail-closed), walau token valid dengan scope `*`.
#[tokio::test]
async fn route_tak_terdaftar_tertutup_500() {
    let app = Router::new()
        .route("/api/fulan", get(|| async { "fulan" }))
        .route_layer(middleware::from_fn(pomace::registry::enforce))
        .layer(middleware::from_fn(pomace::auth::jwt_middleware))
        .layer(Extension(auth_state()))
        .layer(Extension(lengkeng::api::registry()));

    let token = sign("lengkeng", json!(["*"]));
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/fulan")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
}
