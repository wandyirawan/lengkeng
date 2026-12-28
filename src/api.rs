//! Transport JSON. `api` hanya memanggil `domain/`. Route mutasi dijaga
//! `pomace::auth::jwt_middleware` bila IAM dikonfigurasi (pola salak);
//! route baca terbuka.

use std::sync::Arc;

use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json, Router};
use pomace::auth::AuthState;
use serde_json::json;

use crate::state::AppState;

pub mod catalog;

pub fn routes(auth: Option<Arc<AuthState>>) -> Router<AppState> {
    let router = catalog::read_routes();
    match auth {
        Some(auth_state) => {
            let protected = catalog::mutating_routes()
                .layer(middleware::from_fn(pomace::auth::jwt_middleware))
                .layer(Extension(auth_state));
            router.merge(protected)
        }
        None => router.merge(catalog::mutating_routes()),
    }
}

pub(crate) struct ApiError(pub StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "detail": self.1 }))).into_response()
    }
}
