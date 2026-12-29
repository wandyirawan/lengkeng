//! Transport JSON. `api` hanya memanggil `domain/`. Route baca publik;
//! route mutasi dijaga `pomace::auth::jwt_middleware` (gate role) +
//! `pomace::registry::enforce` (gate scope `lengkeng.master.write` +
//! `aud` = app `lengkeng`) bila IAM dikonfigurasi. Tanpa IAM (dev)
//! keduanya tidak dipasang dan semua route terbuka seperti pola salak.

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json, Router};
use pomace::registry::{Registry, RouteDef};
use serde_json::json;

use crate::state::AppState;

pub mod catalog;

/// Permission wajib di klaim `scope` token sanca untuk semua route mutasi
/// master. Selaraskan dengan registrasi app `lengkeng` di sanca.
pub const MASTER_WRITE_PERMISSION: &str = "lengkeng.master.write";

/// Registry route lengkeng terikat app: setiap route API **dan console**
/// dideklarasikan di sini. Route baca publik; route mutasi butuh
/// [`MASTER_WRITE_PERMISSION`]. Route console baca/login publik di
/// registry, tetapi di mode IAM mereka tetap berada di balik
/// `jwt_middleware` (lihat [`routes`]) sehingga tampilan console butuh
/// token lengkeng yang sah; mutasi console butuh permission yang sama
/// dengan mutasi API. Route yang tidak terdaftar ditolak pomace `enforce`
/// (500, fail-closed).
pub fn registry() -> Arc<Registry> {
    Arc::new(Registry::for_app(
        "lengkeng",
        vec![
            RouteDef::public(Method::GET, "/categories"),
            RouteDef::public(Method::GET, "/units-of-measure"),
            RouteDef::public(Method::GET, "/locations"),
            RouteDef::public(Method::GET, "/products"),
            RouteDef::public(Method::GET, "/products/{id}"),
            RouteDef::public(Method::GET, "/products/{id}/variants"),
            RouteDef::public(Method::GET, "/variants/by-sku/{sku}"),
            RouteDef::protected(Method::POST, "/categories", MASTER_WRITE_PERMISSION),
            RouteDef::protected(Method::POST, "/units-of-measure", MASTER_WRITE_PERMISSION),
            RouteDef::protected(Method::POST, "/locations", MASTER_WRITE_PERMISSION),
            RouteDef::protected(Method::POST, "/products", MASTER_WRITE_PERMISSION),
            RouteDef::protected(Method::PATCH, "/products/{id}", MASTER_WRITE_PERMISSION),
            RouteDef::protected(
                Method::POST,
                "/products/{id}/variants",
                MASTER_WRITE_PERMISSION,
            ),
            // Console (#4): halaman baca + login/logout publik di registry…
            RouteDef::public(Method::GET, "/console"),
            RouteDef::public(Method::GET, "/console/login"),
            RouteDef::public(Method::POST, "/console/login"),
            RouteDef::public(Method::POST, "/console/logout"),
            RouteDef::public(Method::GET, "/console/products"),
            RouteDef::public(Method::GET, "/console/products/new"),
            RouteDef::public(Method::GET, "/console/products/{id}"),
            RouteDef::public(Method::GET, "/console/categories"),
            RouteDef::public(Method::GET, "/console/units-of-measure"),
            RouteDef::public(Method::GET, "/console/locations"),
            // …mutasi console butuh permission master yang sama dengan API.
            RouteDef::protected(Method::POST, "/console/products", MASTER_WRITE_PERMISSION),
            RouteDef::protected(
                Method::POST,
                "/console/products/{id}/variants",
                MASTER_WRITE_PERMISSION,
            ),
            RouteDef::protected(
                Method::POST,
                "/console/products/{id}/archive",
                MASTER_WRITE_PERMISSION,
            ),
            RouteDef::protected(Method::POST, "/console/categories", MASTER_WRITE_PERMISSION),
            RouteDef::protected(
                Method::POST,
                "/console/units-of-measure",
                MASTER_WRITE_PERMISSION,
            ),
            RouteDef::protected(Method::POST, "/console/locations", MASTER_WRITE_PERMISSION),
        ],
    ))
}

pub fn routes(state: &AppState) -> Router<AppState> {
    match &state.auth {
        Some(auth_state) => {
            let auth_state = auth_state.clone();
            let registry = registry();
            // Route baca publik tetap lewat `enforce`: route baru yang lupa
            // dideklarasikan tertutup (500), bukan terbuka diam-diam.
            let reads = catalog::read_routes()
                .route_layer(middleware::from_fn(pomace::registry::enforce))
                .layer(Extension(registry.clone()));
            // Urutan layer (pola pomace AGENTS §4): extension paling luar,
            // lalu `jwt_middleware`, lalu `enforce` paling dalam supaya
            // klaim dari JWT sudah ada saat registry memeriksa scope/aud.
            let protected = catalog::mutating_routes()
                .route_layer(middleware::from_fn(pomace::registry::enforce))
                .layer(middleware::from_fn(pomace::auth::jwt_middleware))
                .layer(Extension(auth_state.clone()))
                .layer(Extension(registry.clone()));
            // Console terjaga: `session_gate` paling luar mengubah cookie
            // sesi jadi header Authorization, lalu jwt+registry yang sama
            // dengan API memeriksa token (pola sanca, disesuaikan: lengkeng
            // memverifikasi lewat pomace, bukan kunci sendiri).
            let console_guarded = crate::console::guarded_routes()
                .route_layer(middleware::from_fn(pomace::registry::enforce))
                .layer(middleware::from_fn(pomace::auth::jwt_middleware))
                .layer(Extension(auth_state))
                .layer(Extension(registry.clone()))
                .layer(middleware::from_fn_with_state(
                    state.clone(),
                    crate::console::session_gate,
                ));
            // Login/logout publik (tukar kredensial ke sanca / buang cookie).
            let console_public = crate::console::public_routes()
                .route_layer(middleware::from_fn(pomace::registry::enforce))
                .layer(Extension(registry));
            reads
                .merge(protected)
                .merge(console_guarded)
                .merge(console_public)
        }
        None => catalog::read_routes()
            .merge(catalog::mutating_routes())
            .merge(crate::console::guarded_routes())
            .merge(crate::console::public_routes()),
    }
}

pub(crate) struct ApiError(pub StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "detail": self.1 }))).into_response()
    }
}

#[cfg(test)]
mod tests {
    use pomace::auth::Claims;
    use pomace::registry::Verdict;

    use super::*;

    fn claims(aud: &[&str], scope: &[&str]) -> Claims {
        Claims {
            sub: "u-1".into(),
            email: String::new(),
            role: vec!["admin".into()],
            aud: aud.iter().map(|s| s.to_string()).collect(),
            scope: scope.iter().map(|s| s.to_string()).collect(),
            exp: 0,
        }
    }

    #[test]
    fn registry_mutasi_butuh_permission_master_write() {
        let registry = registry();
        for (method, path) in [
            (Method::POST, "/categories"),
            (Method::POST, "/units-of-measure"),
            (Method::POST, "/locations"),
            (Method::POST, "/products"),
            (Method::PATCH, "/products/{id}"),
            (Method::POST, "/products/{id}/variants"),
        ] {
            assert_eq!(
                registry.check(&method, path),
                Verdict::Permissions(vec![MASTER_WRITE_PERMISSION]),
                "{method} {path}"
            );
        }
    }

    #[test]
    fn registry_baca_publik() {
        let registry = registry();
        for (method, path) in [
            (Method::GET, "/categories"),
            (Method::GET, "/units-of-measure"),
            (Method::GET, "/locations"),
            (Method::GET, "/products"),
            (Method::GET, "/products/{id}"),
            (Method::GET, "/products/{id}/variants"),
            (Method::GET, "/variants/by-sku/{sku}"),
        ] {
            assert_eq!(
                registry.check(&method, path),
                Verdict::Public,
                "{method} {path}"
            );
        }
    }

    #[test]
    fn registry_console_mutasi_butuh_permission_baca_dan_login_publik() {
        let registry = registry();
        for (method, path) in [
            (Method::POST, "/console/products"),
            (Method::POST, "/console/products/{id}/variants"),
            (Method::POST, "/console/products/{id}/archive"),
            (Method::POST, "/console/categories"),
            (Method::POST, "/console/units-of-measure"),
            (Method::POST, "/console/locations"),
        ] {
            assert_eq!(
                registry.check(&method, path),
                Verdict::Permissions(vec![MASTER_WRITE_PERMISSION]),
                "{method} {path}"
            );
        }
        for (method, path) in [
            (Method::GET, "/console"),
            (Method::GET, "/console/login"),
            (Method::POST, "/console/login"),
            (Method::POST, "/console/logout"),
            (Method::GET, "/console/products"),
            (Method::GET, "/console/products/new"),
            (Method::GET, "/console/products/{id}"),
            (Method::GET, "/console/categories"),
            (Method::GET, "/console/units-of-measure"),
            (Method::GET, "/console/locations"),
        ] {
            assert_eq!(
                registry.check(&method, path),
                Verdict::Public,
                "{method} {path}"
            );
        }
    }

    #[test]
    fn registry_route_tak_terdaftar_tertutup_500() {
        let registry = registry();
        let c = claims(&["lengkeng"], &["*"]);
        assert_eq!(
            registry.authorize(&Method::GET, "/tidak-terdaftar", Some(&c)),
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        );
        // Method berbeda di path yang sama juga tidak terdaftar.
        assert_eq!(
            registry.authorize(&Method::DELETE, "/products", Some(&c)),
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        );
    }

    #[test]
    fn registry_permission_kurang_403_tanpa_klaim_401_aud_app_lain_403() {
        let registry = registry();
        // Scope kurang.
        let kurang = claims(&["lengkeng"], &["lengkeng.master.read"]);
        assert_eq!(
            registry.authorize(&Method::POST, "/products", Some(&kurang)),
            Err(StatusCode::FORBIDDEN)
        );
        // Tanpa klaim (belum lewat jwt_middleware).
        assert_eq!(
            registry.authorize(&Method::POST, "/products", None),
            Err(StatusCode::UNAUTHORIZED)
        );
        // Permission lengkap tapi token untuk app lain.
        let app_lain = claims(&["salak"], &[MASTER_WRITE_PERMISSION]);
        assert_eq!(
            registry.authorize(&Method::POST, "/products", Some(&app_lain)),
            Err(StatusCode::FORBIDDEN)
        );
        // Lengkap + aud lengkeng lolos; wildcard juga.
        let ok = claims(&["lengkeng"], &[MASTER_WRITE_PERMISSION]);
        assert_eq!(
            registry.authorize(&Method::POST, "/products", Some(&ok)),
            Ok(())
        );
        let bebas = claims(&["lengkeng"], &["*"]);
        assert_eq!(
            registry.authorize(&Method::PATCH, "/products/{id}", Some(&bebas)),
            Ok(())
        );
    }
}
