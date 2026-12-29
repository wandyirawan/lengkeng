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
use pomace::auth::AuthState;
use pomace::registry::{Registry, RouteDef};
use serde_json::json;

use crate::state::AppState;

pub mod catalog;

/// Permission wajib di klaim `scope` token sanca untuk semua route mutasi
/// master. Selaraskan dengan registrasi app `lengkeng` di sanca.
pub const MASTER_WRITE_PERMISSION: &str = "lengkeng.master.write";

/// Registry route lengkeng terikat app: setiap route API dideklarasikan di
/// sini. Route baca publik; route mutasi butuh [`MASTER_WRITE_PERMISSION`].
/// Route yang tidak terdaftar ditolak pomace `enforce` (500, fail-closed).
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
        ],
    ))
}

pub fn routes(auth: Option<Arc<AuthState>>) -> Router<AppState> {
    match auth {
        Some(auth_state) => {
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
                .layer(Extension(auth_state))
                .layer(Extension(registry));
            reads.merge(protected)
        }
        None => catalog::read_routes().merge(catalog::mutating_routes()),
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
