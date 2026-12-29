//! Console admin server-rendered (tiket #4), mengikuti pola console sanca
//! sejauh masuk akal untuk service terpisah.
//!
//! Perbedaan penting dari sanca: lengkeng **bukan** IAM — ia tidak punya
//! user/password/key sendiri. Jadi login lengkeng adalah tukar kredensial ke
//! sanca (`POST {IAM_URL}/api/auth/login`, `app_slug=lengkeng` — persis jalur
//! yang didokumentasikan seed app lengkeng di sanca), lalu access token
//! disimpan di cookie httpOnly. `session_gate` menyuntikkan header
//! `Authorization: Bearer …` sintetis dari cookie itu, dan verifikasi +
//! otorisasi dilakukan **pomace `jwt_middleware` + registry yang sama** dengan
//! API JSON. Tidak ada jalur verifikasi kedua.
//!
//! Tanpa `IAM_*` (dev) auth tidak dipasang: gate melewatkan request apa
//! adanya dan halaman login menjelaskan mode dev terbuka — sama seperti API.
//!
//! Password hanya diteruskan ke sanca lewat body JSON dan tidak pernah
//! disimpan, di-log, atau dimasukkan ke cookie/template. Refresh token dari
//! sanca dibuang: cookie hanya membawa access token seumur TTL-nya, logout
//! bersifat lokal (token kedaluwarsa sendiri ≤ TTL app di sanca).

pub mod catalog;
pub mod views;

use askama::Template;
use axum::Form;
use axum::Router;
use axum::extract::{Query, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum_extra::extract::CookieJar;
use axum_extra::extract::cookie::{Cookie, SameSite};
use pomace::auth::Claims;
use serde::Deserialize;

use crate::api::MASTER_WRITE_PERMISSION;
use crate::console::views::{ErrorPage, LoginPage, Notice};
use crate::domain::catalog::DomainError;
use crate::state::AppState;

/// Cookie pembawa access token sanca. `httpOnly` supaya tidak bisa dibaca skrip.
pub const ACCESS_COOKIE: &str = "lengkeng_access";
/// Cookie CSRF double-submit (pola sanca `middleware/csrf.rs`).
pub const CSRF_COOKIE: &str = "lengkeng_csrf";
/// Nama field hidden CSRF di setiap form console.
pub const CSRF_FIELD: &str = "_csrf";

const CLEAR_ACCESS: &str = "lengkeng_access=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax";

/// Route publik console: login + logout. Didaftarkan publik di registry;
/// di IAM mode `enforce` tetap memasangnya (route tak terdaftar = 500).
pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/console/login", get(login_page).post(login_submit))
        .route("/console/logout", post(logout))
}

/// Route console yang butuh sesi (halaman + mutasi). Layering-nya dipasang
/// `api::routes` sama seperti mutasi JSON: `session_gate` (paling luar,
/// dari cookie jadi header) → `jwt_middleware` → registry `enforce`.
pub fn guarded_routes() -> Router<AppState> {
    catalog::routes()
}

/// Identitas tampilan untuk handler console: siapa yang sedang melihat dan
/// bolehkah ia melihat form/tombol mutasi. Di dev tanpa IAM selalu boleh.
pub struct Identity {
    pub email: String,
    pub can_write: bool,
    pub iam_mode: bool,
}

pub fn identity(state: &AppState, claims: Option<&Claims>) -> Identity {
    let iam_mode = state.auth.is_some();
    match claims {
        Some(c) => Identity {
            email: if c.email.trim().is_empty() {
                c.sub.clone()
            } else {
                c.email.clone()
            },
            can_write: pomace::auth::has_scope(c, MASTER_WRITE_PERMISSION)
                || c.role.iter().any(|r| r == "superadmin"),
            iam_mode,
        },
        None => Identity {
            email: if iam_mode {
                String::new()
            } else {
                "dev (tanpa IAM)".to_string()
            },
            // Tanpa klaim di mode IAM seharusnya tidak sampai ke handler
            // (jwt_middleware menolak lebih dulu); `false` adalah default aman.
            can_write: !iam_mode,
            iam_mode,
        },
    }
}

/// Cookie `Secure` hanya bila IAM dijangkau lewat HTTPS (dev lokal http tetap
/// bisa login; browser membuang cookie Secure di http non-localhost).
pub fn cookie_secure(state: &AppState) -> bool {
    let iam_https = state
        .cfg
        .iam
        .as_ref()
        .is_some_and(|iam| iam.iam_url.starts_with("https://"));
    let jwks_https = state
        .auth
        .as_ref()
        .is_some_and(|a| a.jwks_url.starts_with("https://"));
    iam_https || jwks_https
}

/// Token CSRF: yang sudah ada di cookie, atau baru kalau belum ada.
pub fn csrf_token(jar: &CookieJar) -> String {
    match jar.get(CSRF_COOKIE) {
        Some(existing) if !existing.value().is_empty() => existing.value().to_string(),
        _ => fresh_csrf_token(),
    }
}

pub fn csrf_cookie(token: &str, secure: bool) -> Cookie<'static> {
    Cookie::build((CSRF_COOKIE, token.to_string()))
        .path("/console")
        .same_site(SameSite::Lax)
        .http_only(false)
        .secure(secure)
        .build()
}

pub fn csrf_matches(jar: &CookieJar, submitted: &str) -> bool {
    let Some(expected) = jar.get(CSRF_COOKIE).map(Cookie::value) else {
        return false;
    };
    let (a, b) = (expected.as_bytes(), submitted.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

fn fresh_csrf_token() -> String {
    use rand::TryRngCore;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng
        .try_fill_bytes(&mut bytes)
        .expect("RNG sistem harus selalu tersedia");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Ambil satu nilai cookie dari header `Cookie` mentah (gate berjalan sebagai
/// middleware, tidak punya akses ekstraktor CookieJar).
fn cookie_value<'a>(cookie_header: Option<&'a str>, name: &str) -> Option<&'a str> {
    cookie_header?.split(';').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key.trim() == name).then(|| value.trim())
    })
}

/// Terima hanya path lokal sebagai tujuan redirect `next` (anti open-redirect,
/// pola sanca `safe_next`).
pub fn safe_next(raw: &str) -> Option<String> {
    let path = raw.trim();
    if !path.starts_with('/') || path.starts_with("//") || path.len() > 2048 {
        return None;
    }
    Some(path.to_string())
}

/// Percent-encode komponen query (untuk `next` dan `?ok=`).
pub fn encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn redirect_to_login(next: Option<&str>, secure: bool) -> Response {
    let target = match next.and_then(safe_next) {
        Some(path) => format!("/console/login?next={}", encode_component(&path)),
        None => "/console/login".to_string(),
    };
    let mut response = Redirect::to(&target).into_response();
    append_clear_access(&mut response, secure);
    response
}

fn append_clear_access(response: &mut Response, secure: bool) {
    let line = if secure {
        format!("{CLEAR_ACCESS}; Secure")
    } else {
        CLEAR_ACCESS.to_string()
    };
    if let Ok(value) = header::HeaderValue::from_str(&line) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
}

/// 303 ke halaman login sekaligus membuang cookie yang tidak sah. `next`
/// hanya dibawa untuk GET karena body POST tidak bisa diputar ulang.
fn login_redirect_for(request: &Request, secure: bool) -> Response {
    let next = if request.method() == axum::http::Method::GET {
        request
            .uri()
            .path_and_query()
            .map(|pq| pq.as_str().to_string())
    } else {
        None
    };
    redirect_to_login(next.as_deref(), secure)
}

fn error_page_response(status: StatusCode, title: &'static str, message: &str) -> Response {
    let page = ErrorPage {
        title,
        message: message.to_string(),
    };
    match page.render() {
        Ok(body) => (status, axum::response::Html(body)).into_response(),
        Err(err) => {
            tracing::error!(error = %err, "gagal merender template error console");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Terjadi kesalahan di server.",
            )
                .into_response()
        }
    }
}

/// Middleware sesi console (paling luar di guarded routes). Di mode dev
/// (tanpa IAM) request dilewatkan. Di mode IAM:
/// - tanpa cookie access → 303 ke login (`next` untuk GET);
/// - dengan cookie → header `Authorization` sintetis, lalu response 401 dari
///   `jwt_middleware` diubah menjadi 303 ke login + cookie dibuang,
///   403 kosong dari registry `enforce` menjadi halaman HTML 403 manusiawi.
pub async fn session_gate(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    if state.auth.is_none() {
        return next.run(request).await;
    }
    let secure = cookie_secure(&state);
    let cookie_header = request
        .headers()
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let access = cookie_value(cookie_header.as_deref(), ACCESS_COOKIE)
        .unwrap_or_default()
        .to_string();
    if access.is_empty() {
        return login_redirect_for(&request, secure);
    }
    if let Ok(value) = format!("Bearer {access}").parse() {
        request.headers_mut().insert(header::AUTHORIZATION, value);
    }
    // Tujuan `next` ditangkap sebelum request dijalankan: setelah
    // `next.run`, URI asli sudah tidak tersedia lagi.
    let next_path = if request.method() == axum::http::Method::GET {
        request
            .uri()
            .path_and_query()
            .map(|pq| pq.as_str().to_string())
    } else {
        None
    };
    let response = next.run(request).await;
    // Penolakan jwt_middleware/registry berupa StatusCode polos tanpa
    // content-type; 403 dari handler (mis. CSRF) sudah HTML dan dibiarkan.
    let bare_status = !response.headers().contains_key(header::CONTENT_TYPE);
    match response.status() {
        StatusCode::UNAUTHORIZED if bare_status => redirect_to_login(next_path.as_deref(), secure),
        StatusCode::FORBIDDEN if bare_status => error_page_response(
            StatusCode::FORBIDDEN,
            "Tidak punya izin",
            "Token Anda tidak memiliki izin lengkeng.master.write untuk mengubah data master. \
             Minta admin sanca memberi role lengkeng yang membawa permission ini, lalu masuk lagi.",
        ),
        _ => response,
    }
}

/// Pesan error domain yang manusiawi untuk form (bukan JSON mentah), dengan
/// status HTTP yang sama seperti pemetaan API (`api/catalog.rs`).
pub fn human_error(err: &DomainError) -> (StatusCode, String) {
    match err {
        DomainError::InvalidSlug(s) => (
            StatusCode::BAD_REQUEST,
            format!(
                "\"{s}\" bukan slug/SKU yang valid. Gunakan huruf kecil a–z, angka, dan satu strip penghubung antar kata — contoh: kaos-polos-01."
            ),
        ),
        DomainError::EmptyField(field) => {
            let label = match *field {
                "name" => "Nama",
                "slug" => "Slug",
                "code" => "Kode",
                other => other,
            };
            (StatusCode::BAD_REQUEST, format!("{label} wajib diisi."))
        }
        DomainError::InvalidStatus(s) => (
            StatusCode::BAD_REQUEST,
            format!("Status \"{s}\" tidak dikenal. Pilih draft, aktif, atau diarsipkan."),
        ),
        DomainError::InvalidOptionValues => (
            StatusCode::BAD_REQUEST,
            "Pilihan varian harus berupa JSON object, contoh: {\"ukuran\":\"M\"}. Kosongkan field ini bila tidak ada pilihan.".to_string(),
        ),
        DomainError::DuplicateSku(s) => (
            StatusCode::CONFLICT,
            format!(
                "SKU \"{s}\" sudah dipakai varian lain. SKU tidak bisa diubah setelah dibuat — pilih SKU baru yang belum dipakai."
            ),
        ),
        DomainError::DuplicateSlug(s) => (
            StatusCode::CONFLICT,
            format!("Slug \"{s}\" sudah dipakai. Pilih slug lain yang belum dipakai."),
        ),
        DomainError::DuplicateCode(c) => (
            StatusCode::CONFLICT,
            format!("Kode \"{c}\" sudah dipakai. Pilih kode lain yang belum dipakai."),
        ),
        DomainError::CategoryNotFound => (
            StatusCode::NOT_FOUND,
            "Kategori yang dipilih tidak ditemukan. Pilih ulang kategori dari daftar.".to_string(),
        ),
        DomainError::ProductNotFound => (
            StatusCode::NOT_FOUND,
            "Produk tidak ditemukan. Produk mungkin sudah tidak ada — kembali ke daftar produk.".to_string(),
        ),
        DomainError::UnitNotFound => (
            StatusCode::NOT_FOUND,
            "Satuan yang dipilih tidak ditemukan. Pilih ulang satuan dari daftar.".to_string(),
        ),
        DomainError::InvalidPagination(m) => (StatusCode::BAD_REQUEST, m.clone()),
        DomainError::Database(e) => {
            tracing::error!(error = %e, "db error pada form console");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Terjadi kesalahan di server saat menyimpan. Coba lagi; bila tetap gagal, hubungi admin."
                    .to_string(),
            )
        }
    }
}

pub fn render<T: Template>(template: T) -> Result<axum::response::Html<String>, Response> {
    template.render().map(axum::response::Html).map_err(|err| {
        tracing::error!(error = %err, "gagal merender template console");
        error_page_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Terjadi kesalahan",
            "Halaman tidak bisa ditampilkan. Coba muat ulang; bila tetap gagal, hubungi admin.",
        )
    })
}

pub fn csrf_rejected(jar: CookieJar) -> Response {
    let _ = jar;
    error_page_response(
        StatusCode::FORBIDDEN,
        "Permintaan ditolak",
        "Token keamanan form tidak cocok atau sudah kedaluwarsa. Muat ulang halaman lalu coba lagi.",
    )
}

/// Query notice setelah redirect PRG: `?ok=<teks>`.
#[derive(Debug, Default, Deserialize)]
pub struct NoticeQuery {
    #[serde(default)]
    pub ok: Option<String>,
}

pub fn notice_from(query: &NoticeQuery) -> Option<Notice> {
    query.ok.as_ref().map(|text| Notice {
        ok: true,
        text: text.clone(),
    })
}

// ---------------------------------------------------------------------------
// Login / logout
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
pub struct LoginQuery {
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LoginForm {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub _csrf: String,
    #[serde(default)]
    pub next: String,
}

#[derive(Debug, Deserialize)]
pub struct LogoutForm {
    #[serde(default)]
    pub _csrf: String,
}

fn login_response(
    state: &AppState,
    jar: CookieJar,
    email: &str,
    next: &str,
    status: StatusCode,
    error: Option<&str>,
) -> Response {
    let token = csrf_token(&jar);
    let page = LoginPage {
        csrf: token.clone(),
        email: email.to_string(),
        error: error.map(str::to_string),
        next: safe_next(next).unwrap_or_default(),
        dev_open: state.auth.is_none(),
    };
    match render(page) {
        Ok(body) => (
            status,
            jar.add(csrf_cookie(&token, cookie_secure(state))),
            body,
        )
            .into_response(),
        Err(resp) => resp,
    }
}

/// GET /console/login — form biasa (tanpa JS) dengan token CSRF.
async fn login_page(
    State(state): State<AppState>,
    jar: CookieJar,
    Query(query): Query<LoginQuery>,
) -> Response {
    login_response(
        &state,
        jar,
        "",
        query.next.as_deref().unwrap_or_default(),
        StatusCode::OK,
        None,
    )
}

#[derive(Deserialize)]
struct SancaLoginResponse {
    access_token: String,
    expires_in: i64,
}

/// POST /console/login — tukar email + password ke sanca
/// (`app_slug = lengkeng`, token beraud lengkeng), simpan access token di
/// cookie httpOnly. Password tidak disimpan maupun di-log di lengkeng.
async fn login_submit(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<LoginForm>,
) -> Response {
    if !csrf_matches(&jar, &form._csrf) {
        return csrf_rejected(jar);
    }
    // Mode dev tanpa IAM: tidak ada yang ditukar, langsung masuk.
    let Some(iam) = state.cfg.iam.as_ref() else {
        return Redirect::to("/console/products").into_response();
    };

    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            tracing::error!(error = %err, "gagal membuat HTTP client untuk login sanca");
            return login_response(
                &state,
                jar,
                &form.email,
                &form.next,
                StatusCode::BAD_GATEWAY,
                Some("Server IAM tidak bisa dihubungi. Coba lagi sebentar lagi."),
            );
        }
    };
    let url = format!("{}/api/auth/login", iam.iam_url.trim_end_matches('/'));
    let sent = client
        .post(&url)
        .json(&serde_json::json!({
            "email": form.email,
            "password": form.password,
            "app_slug": iam.app_slug,
        }))
        .send()
        .await;

    let resp = match sent {
        Ok(r) => r,
        Err(err) => {
            // Hanya jenis error transport yang dicatat — tidak ada body,
            // tidak ada kredensial di jalur log ini.
            tracing::warn!(error = %err, "login ke sanca gagal dihubungi");
            return login_response(
                &state,
                jar,
                &form.email,
                &form.next,
                StatusCode::BAD_GATEWAY,
                Some("Server IAM tidak bisa dihubungi. Coba lagi sebentar lagi."),
            );
        }
    };

    match resp.status() {
        StatusCode::OK => match resp.json::<SancaLoginResponse>().await {
            Ok(tokens) => {
                let max_age = tokens.expires_in.clamp(1, 86_400);
                let cookie = Cookie::build((ACCESS_COOKIE, tokens.access_token))
                    .path("/")
                    .http_only(true)
                    .same_site(SameSite::Lax)
                    .secure(cookie_secure(&state))
                    .max_age(time::Duration::seconds(max_age))
                    .build();
                let target =
                    safe_next(&form.next).unwrap_or_else(|| "/console/products".to_string());
                (jar.add(cookie), Redirect::to(&target)).into_response()
            }
            Err(err) => {
                tracing::error!(error = %err, "respons login sanca tidak bisa dibaca");
                login_response(
                    &state,
                    jar,
                    &form.email,
                    &form.next,
                    StatusCode::BAD_GATEWAY,
                    Some("Respons server IAM tidak terbaca. Coba lagi sebentar lagi."),
                )
            }
        },
        StatusCode::TOO_MANY_REQUESTS => login_response(
            &state,
            jar,
            &form.email,
            &form.next,
            StatusCode::TOO_MANY_REQUESTS,
            Some("Terlalu banyak percobaan masuk. Tunggu beberapa menit lalu coba lagi."),
        ),
        // 401 dan status lain dari sanca: satu pesan untuk semua kegagalan
        // kredensial supaya tidak membocorkan email mana yang terdaftar.
        _ => login_response(
            &state,
            jar,
            &form.email,
            &form.next,
            StatusCode::UNAUTHORIZED,
            Some("Email atau password tidak cocok."),
        ),
    }
}

/// POST /console/logout — buang cookie access token (lokal lengkeng; token
/// sanca kedaluwarsa sendiri dalam TTL app-nya).
async fn logout(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<LogoutForm>,
) -> Response {
    if !csrf_matches(&jar, &form._csrf) {
        return csrf_rejected(jar);
    }
    let mut response = Redirect::to("/console/login").into_response();
    append_clear_access(&mut response, cookie_secure(&state));
    let _ = jar;
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_next_hanya_path_lokal() {
        assert_eq!(safe_next("/console/products").unwrap(), "/console/products");
        assert!(safe_next("//evil.example").is_none());
        assert!(safe_next("https://evil.example").is_none());
        assert!(safe_next("").is_none());
    }

    #[test]
    fn encode_component_aman_untuk_query() {
        assert_eq!(
            encode_component("/console/products"),
            "%2Fconsole%2Fproducts"
        );
        assert_eq!(encode_component("a b"), "a%20b");
    }

    #[test]
    fn pesan_error_manusiawi() {
        let (s, msg) = human_error(&DomainError::DuplicateSku("kaos-01".into()));
        assert_eq!(s, StatusCode::CONFLICT);
        assert!(
            msg.contains("kaos-01") && msg.contains("sudah dipakai"),
            "{msg}"
        );
        let (s, msg) = human_error(&DomainError::InvalidSlug("Kaos Merah".into()));
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(msg.contains("valid"), "{msg}");
    }
}
