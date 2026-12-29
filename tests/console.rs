//! Test console admin lewat router nyata (tiket #4):
//! - dev tanpa IAM: halaman & form jalan terbuka end-to-end (tambah
//!   produk → varian → arsip, error SKU duplikat/slug invalid manusiawi,
//!   CSRF wajib);
//! - IAM diset: tanpa cookie sesi → redirect login; cookie token tanpa
//!   scope `lengkeng.master.write` → 403 manusiawi pada mutasi; token
//!   lengkap → mutasi lolos lewat cookie httpOnly (gate → jwt → registry).
//!
//! Kunci RSA di file ini kunci uji sekali pakai, sama dengan
//! `tests/registry.rs`.

use std::sync::{Arc, RwLock};

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use lengkeng::console::encode_component;
use lengkeng::startup::build_app;
use pomace::auth::AuthState;
use serde_json::json;
use sqlx::PgPool;
use tower::ServiceExt;

const TEST_KID: &str = "lengkeng-console-test-kid";
const EXP_JAUH: u64 = 4_102_444_800;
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
        audience: None,
        mutating_roles: vec!["admin".to_string()],
    })
}

fn sign(scope: serde_json::Value, exp: u64, aud: &str) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(TEST_KID.to_string());
    let key = EncodingKey::from_rsa_pem(TEST_PRIVATE_KEY_PEM.as_bytes())
        .expect("kunci uji harus bisa dipakai menandatangani");
    let claims = json!({
        "sub": "u-console-test",
        "email": "admin@example.com",
        "role": ["admin"],
        "scope": scope,
        "aud": aud,
        "exp": exp,
    });
    encode(&header, &claims, &key).expect("token uji harus bisa ditandatangani")
}

fn build(pool: &PgPool, iam: bool) -> axum::Router {
    let mut state = lengkeng::state::AppState::with_pool(pool.clone()).unwrap();
    if iam {
        state.auth = Some(auth_state());
    }
    build_app(state)
}

async fn call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    form: Option<&str>,
    cookie: Option<String>,
) -> (StatusCode, HeaderMap, String) {
    let mut builder = Request::builder().method(method).uri(uri);
    if form.is_some() {
        builder = builder.header("content-type", "application/x-www-form-urlencoded");
    }
    if let Some(c) = cookie {
        builder = builder.header("cookie", c);
    }
    let res = app
        .clone()
        .oneshot(
            builder
                .body(Body::from(form.unwrap_or_default().to_string()))
                .unwrap_or_else(|e| panic!("uri tidak valid {uri:?}: {e}")),
        )
        .await
        .unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

fn form_body(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", encode_component(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Ambil token CSRF dari hidden field + nilai cookie-nya dari Set-Cookie.
fn extract_csrf(body: &str, headers: &HeaderMap) -> (String, String) {
    let marker = "name=\"_csrf\" value=\"";
    let start = body.find(marker).expect("form harus membawa _csrf") + marker.len();
    let end = body[start..].find('"').expect("nilai _csrf valid") + start;
    let token = body[start..end].to_string();
    let cookie = headers
        .get_all("set-cookie")
        .iter()
        .find_map(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .expect("respons harus memasang cookie csrf")
        .to_string();
    (token, cookie)
}

fn location(headers: &HeaderMap) -> String {
    headers
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

/// Dev tanpa IAM: alur lengkap browser (form POST + redirect), error
/// manusiawi, dan CSRF wajib.
#[sqlx::test]
async fn dev_alur_produk_varian_arsip_dan_error_manusiawi(pool: PgPool) {
    let app = build(&pool, false);

    // Halaman login mode dev menjelaskan terbuka, produk bisa dibuka langsung.
    let (s, _, body) = call(&app, Method::GET, "/console/login", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(body.contains("Mode dev"), "{body}");
    let (s, _, body) = call(&app, Method::GET, "/console/products", None, None).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert!(body.contains("Tidak ada produk"), "{body}");

    // Form tambah produk: ambil CSRF dari halaman form.
    let (s, h, body) = call(&app, Method::GET, "/console/products/new", None, None).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let (csrf, csrf_cookie) = extract_csrf(&body, &h);

    // Tanpa CSRF ditolak 403.
    let body_form = form_body(&[
        ("name", "Kaos"),
        ("slug", "kaos-polos"),
        ("status", "draft"),
    ]);
    let (s, _, _) = call(
        &app,
        Method::POST,
        "/console/products",
        Some(&body_form),
        Some(csrf_cookie.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Dengan CSRF: slug invalid tampil manusiawi, bukan JSON.
    let body_form = form_body(&[
        ("name", "Kaos"),
        ("slug", "Kaos Merah!"),
        ("status", "draft"),
        ("_csrf", &csrf),
    ]);
    let (s, _, body) = call(
        &app,
        Method::POST,
        "/console/products",
        Some(&body_form),
        Some(csrf_cookie.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.contains("bukan slug/SKU yang valid"), "{body}");
    assert!(!body.contains("\"detail\""), "{body}");

    // Produk valid → 303 ke detail.
    let body_form = form_body(&[
        ("name", "Kaos Polos"),
        ("slug", "kaos-polos"),
        ("status", "active"),
        ("_csrf", &csrf),
    ]);
    let (s, h, _) = call(
        &app,
        Method::POST,
        "/console/products",
        Some(&body_form),
        Some(csrf_cookie.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER, "{h:?}");
    let detail = location(&h);
    assert!(detail.starts_with("/console/products/"), "{detail}");
    let pid = detail
        .trim_start_matches("/console/products/")
        .split(['?', '/'])
        .next()
        .unwrap()
        .to_string();

    // Slug duplikat → 409 manusiawi.
    let (s, _, body) = call(
        &app,
        Method::POST,
        "/console/products",
        Some(&body_form),
        Some(csrf_cookie.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{body}");
    assert!(body.contains("sudah dipakai"), "{body}");

    // Detail memuat form varian; tambah SKU valid → 303.
    let (s, h, body) = call(&app, Method::GET, &detail, None, None).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert!(body.contains("Kaos Polos"), "{body}");
    let (csrf, csrf_cookie) = extract_csrf(&body, &h);
    let variant = form_body(&[
        ("sku", "kaos-polos-putih-m"),
        ("option_values", "{\"ukuran\":\"M\"}"),
        ("status", "active"),
        ("_csrf", &csrf),
    ]);
    let (s, _, _) = call(
        &app,
        Method::POST,
        &format!("/console/products/{pid}/variants"),
        Some(&variant),
        Some(csrf_cookie.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);

    // SKU duplikat → 409 dengan pesan jelas (bukan JSON mentah).
    let (s, _, body) = call(
        &app,
        Method::POST,
        &format!("/console/products/{pid}/variants"),
        Some(&variant),
        Some(csrf_cookie.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{body}");
    assert!(
        body.contains("kaos-polos-putih-m") && body.contains("sudah dipakai varian lain"),
        "{body}"
    );

    // Kategori via console + tampil di halaman referensi.
    let (s, h, body) = call(&app, Method::GET, "/console/categories", None, None).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let (csrf, csrf_cookie) = extract_csrf(&body, &h);
    let cat = form_body(&[("slug", "Pakaian"), ("name", "Pakaian"), ("_csrf", &csrf)]);
    let (s, _, _) = call(
        &app,
        Method::POST,
        "/console/categories",
        Some(&cat),
        Some(csrf_cookie.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let (s, _, body) = call(&app, Method::GET, "/console/categories", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(body.contains("pakaian"), "{body}");

    // Arsipkan produk → detail menampilkan status arsip.
    let archive = form_body(&[("_csrf", &csrf)]);
    let (s, _, _) = call(
        &app,
        Method::POST,
        &format!("/console/products/{pid}/archive"),
        Some(&archive),
        Some(csrf_cookie),
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    let (s, _, body) = call(
        &app,
        Method::GET,
        &format!("/console/products/{pid}"),
        None,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert!(body.contains("archived"), "{body}");
    assert!(body.contains("sudah diarsipkan"), "{body}");
}

/// IAM diset: cookie sesi adalah satu-satunya jalan ke console; mutasi
/// tetap butuh scope `lengkeng.master.write` (403 manusiawi), token
/// kedaluwarsa dilempar ke login.
#[sqlx::test]
async fn iam_cookie_gate_scope_dan_kedaluwarsa(pool: PgPool) {
    let app = build(&pool, true);

    // Tanpa cookie → 303 login dengan next.
    let (s, h, _) = call(&app, Method::GET, "/console/products", None, None).await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    assert!(location(&h).starts_with("/console/login?next="), "{h:?}");

    // Token tanpa scope tulis: halaman baca boleh, mutasi 403 manusiawi.
    let read_only = sign(json!([]), EXP_JAUH, "lengkeng");
    let cookie = format!("lengkeng_access={read_only}");
    let (s, h, body) = call(
        &app,
        Method::GET,
        "/console/products",
        None,
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert!(body.contains("admin@example.com"), "{body}");
    let (csrf, csrf_cookie) = extract_csrf(&body, &h);
    let both = format!("{cookie}; {csrf_cookie}");
    let body_form = form_body(&[
        ("name", "Kaos"),
        ("slug", "kaos-iam"),
        ("status", "draft"),
        ("_csrf", &csrf),
    ]);
    let (s, _, body) = call(
        &app,
        Method::POST,
        "/console/products",
        Some(&body_form),
        Some(both),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{body}");
    assert!(body.contains("Tidak punya izin"), "{body}");
    assert!(body.contains("lengkeng.master.write"), "{body}");

    // Token lengkap: mutasi lewat cookie lolos (gate → jwt → registry).
    let writer = sign(json!(["lengkeng.master.write"]), EXP_JAUH, "lengkeng");
    let cookie = format!("lengkeng_access={writer}");
    let (s, h, body) = call(
        &app,
        Method::GET,
        "/console/products/new",
        None,
        Some(cookie.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let (csrf, csrf_cookie) = extract_csrf(&body, &h);
    let form2 = form_body(&[
        ("name", "Kaos"),
        ("slug", "kaos-iam"),
        ("status", "draft"),
        ("_csrf", &csrf),
    ]);
    let both2 = format!("lengkeng_access={writer}; {csrf_cookie}");
    let (s, h, body) = call(
        &app,
        Method::POST,
        "/console/products",
        Some(&form2),
        Some(both2),
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER, "{body} {h:?}");
    assert!(location(&h).starts_with("/console/products/"), "{h:?}");

    // Token kedaluwarsa → dilempar ke login dan cookie dibersihkan.
    let expired = sign(json!(["lengkeng.master.write"]), 1, "lengkeng");
    let (s, h, _) = call(
        &app,
        Method::GET,
        "/console/products",
        None,
        Some(format!("lengkeng_access={expired}")),
    )
    .await;
    assert_eq!(s, StatusCode::SEE_OTHER);
    assert!(location(&h).starts_with("/console/login"), "{h:?}");
    let set_cookie = h
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(set_cookie.contains("lengkeng_access=;"), "{set_cookie}");
}
