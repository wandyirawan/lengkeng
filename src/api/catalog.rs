//! Handler master lite. Tidak ada route/field yang mengubah SKU varian.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::api::ApiError;
use crate::db::catalog::{Category, Location, Product, ProductVariant, UnitOfMeasure};
use crate::domain::catalog::{self, DomainError, ProductUpdate};
use crate::state::AppState;

pub fn mutating_routes() -> Router<AppState> {
    Router::new()
        .route("/categories", post(create_category))
        .route("/units-of-measure", post(create_unit))
        .route("/locations", post(create_location))
        .route("/products", post(create_product))
        .route("/products/{id}", patch(update_product))
        .route("/products/{id}/variants", post(create_variant))
}

pub fn read_routes() -> Router<AppState> {
    Router::new()
        .route("/categories", get(list_categories))
        .route("/units-of-measure", get(list_units))
        .route("/locations", get(list_locations))
        .route("/products", get(list_products))
        .route("/products/{id}", get(get_product))
        .route("/products/{id}/variants", get(list_variants))
        .route("/variants/by-sku/{sku}", get(variant_by_sku))
}

impl From<DomainError> for ApiError {
    fn from(e: DomainError) -> Self {
        let (status, detail) = match &e {
            DomainError::InvalidSlug(s) => (StatusCode::BAD_REQUEST, format!("invalid slug: {s}")),
            DomainError::EmptyField(k) => {
                (StatusCode::BAD_REQUEST, format!("{k} must not be empty"))
            }
            DomainError::InvalidStatus(s) => (StatusCode::BAD_REQUEST, s.clone()),
            DomainError::InvalidOptionValues => (
                StatusCode::BAD_REQUEST,
                "option_values must be a JSON object".into(),
            ),
            DomainError::DuplicateSku(s) => {
                (StatusCode::CONFLICT, format!("sku already exists: {s}"))
            }
            DomainError::DuplicateSlug(s) => {
                (StatusCode::CONFLICT, format!("slug already exists: {s}"))
            }
            DomainError::DuplicateCode(c) => {
                (StatusCode::CONFLICT, format!("code already exists: {c}"))
            }
            DomainError::CategoryNotFound => (StatusCode::NOT_FOUND, "category not found".into()),
            DomainError::ProductNotFound => (StatusCode::NOT_FOUND, "product not found".into()),
            DomainError::UnitNotFound => {
                (StatusCode::NOT_FOUND, "unit of measure not found".into())
            }
            DomainError::InvalidPagination(m) => (StatusCode::BAD_REQUEST, m.clone()),
            DomainError::Database(e) => {
                tracing::error!(error = %e, "db error pada route katalog");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".into(),
                )
            }
        };
        Self(status, detail)
    }
}

#[derive(Debug, Deserialize)]
struct SlugNameBody {
    slug: Option<String>,
    code: Option<String>,
    name: String,
}

async fn create_category(
    State(s): State<AppState>,
    Json(b): Json<SlugNameBody>,
) -> Result<Json<Category>, ApiError> {
    let slug = b
        .slug
        .ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "slug is required".into()))?;
    Ok(Json(
        catalog::create_category(&s.pool, &slug, &b.name).await?,
    ))
}
/// Query list. Semua field string supaya parse manual bisa membalas
/// 400 bentuk `{"detail": …}` yang konsisten (bukan rejection axum).
/// `status`/`category_id` hanya dipakai list products; diabaikan list lain
/// (kategori/UoM/lokasi memang tidak punya kolom status).
#[derive(Debug, Deserialize)]
struct ListQuery {
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    category_id: Option<String>,
    #[serde(default)]
    limit: Option<String>,
    #[serde(default)]
    offset: Option<String>,
}

fn parse_page(query: &ListQuery) -> Result<(Option<i64>, Option<i64>), ApiError> {
    let limit = query
        .limit
        .as_deref()
        .map(|v| {
            v.parse::<i64>()
                .map_err(|_| ApiError(StatusCode::BAD_REQUEST, "limit must be an integer".into()))
        })
        .transpose()?;
    let offset = query
        .offset
        .as_deref()
        .map(|v| {
            v.parse::<i64>()
                .map_err(|_| ApiError(StatusCode::BAD_REQUEST, "offset must be an integer".into()))
        })
        .transpose()?;
    Ok((limit, offset))
}

async fn list_categories(
    State(s): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Category>>, ApiError> {
    let (limit, offset) = parse_page(&query)?;
    Ok(Json(
        catalog::list_categories(&s.pool, query.q, limit, offset).await?,
    ))
}
async fn create_unit(
    State(s): State<AppState>,
    Json(b): Json<SlugNameBody>,
) -> Result<Json<UnitOfMeasure>, ApiError> {
    let code = b
        .code
        .ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "code is required".into()))?;
    Ok(Json(catalog::create_unit(&s.pool, &code, &b.name).await?))
}
async fn list_units(
    State(s): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<UnitOfMeasure>>, ApiError> {
    let (limit, offset) = parse_page(&query)?;
    Ok(Json(
        catalog::list_units(&s.pool, query.q, limit, offset).await?,
    ))
}
async fn create_location(
    State(s): State<AppState>,
    Json(b): Json<SlugNameBody>,
) -> Result<Json<Location>, ApiError> {
    let code = b
        .code
        .ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "code is required".into()))?;
    Ok(Json(
        catalog::create_location(&s.pool, &code, &b.name).await?,
    ))
}
async fn list_locations(
    State(s): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Location>>, ApiError> {
    let (limit, offset) = parse_page(&query)?;
    Ok(Json(
        catalog::list_locations(&s.pool, query.q, limit, offset).await?,
    ))
}

#[derive(Debug, Deserialize)]
struct ProductBody {
    name: String,
    slug: String,
    #[serde(default)]
    category_id: Option<Uuid>,
    #[serde(default)]
    status: Option<String>,
}

async fn create_product(
    State(s): State<AppState>,
    Json(b): Json<ProductBody>,
) -> Result<(StatusCode, Json<Product>), ApiError> {
    let p = catalog::create_product(
        &s.pool,
        &b.name,
        &b.slug,
        b.category_id,
        b.status.as_deref(),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[derive(Debug, Deserialize)]
struct ProductPatch {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    slug: Option<String>,
    /// Absent = biarkan; null = kosongkan. Dibaca mentah supaya dua
    /// keadaan itu bisa dibedakan.
    #[serde(default)]
    category_id: Option<Value>,
    #[serde(default)]
    status: Option<String>,
}

async fn update_product(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Json(b): Json<ProductPatch>,
) -> Result<Json<Product>, ApiError> {
    let category_id = match &b.category_id {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => Some(Some(
            v.as_str()
                .and_then(|x| Uuid::parse_str(x).ok())
                .ok_or_else(|| {
                    ApiError(StatusCode::BAD_REQUEST, "category_id must be a uuid".into())
                })?,
        )),
    };
    let upd = ProductUpdate {
        name: b.name,
        slug: b.slug,
        category_id,
        status: b.status,
    };
    Ok(Json(catalog::update_product(&s.pool, id, &upd).await?))
}

async fn list_products(
    State(s): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Product>>, ApiError> {
    let (limit, offset) = parse_page(&query)?;
    let category_id = query
        .category_id
        .as_deref()
        .map(|v| {
            Uuid::parse_str(v)
                .map_err(|_| ApiError(StatusCode::BAD_REQUEST, "category_id must be a uuid".into()))
        })
        .transpose()?;
    Ok(Json(
        catalog::list_products(&s.pool, query.q, query.status, category_id, limit, offset).await?,
    ))
}

/// Lookup varian by-SKU: varian + induk produk ringkas (`id`, `slug`,
/// `name`). SKU tak valid = 400, tak ada = 404.
async fn variant_by_sku(
    State(s): State<AppState>,
    Path(sku): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (variant, product) = catalog::variant_by_sku(&s.pool, &sku)
        .await?
        .ok_or_else(|| not_found("variant not found"))?;
    Ok(Json(json!({
        "id": variant.id, "product_id": variant.product_id, "sku": variant.sku,
        "option_values": variant.option_values, "base_unit_id": variant.base_unit_id,
        "status": variant.status, "created_at": variant.created_at,
        "updated_at": variant.updated_at,
        "product": {"id": product.id, "slug": product.slug, "name": product.name},
    })))
}

async fn get_product(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let product = catalog::get_product(&s.pool, id)
        .await?
        .ok_or_else(|| not_found("product not found"))?;
    let variants = catalog::list_variants(&s.pool, id).await?;
    Ok(Json(json!({
        "id": product.id, "name": product.name, "slug": product.slug,
        "category_id": product.category_id, "status": product.status,
        "created_at": product.created_at, "updated_at": product.updated_at,
        "variants": variants,
    })))
}

#[derive(Debug, Deserialize)]
struct VariantBody {
    sku: String,
    #[serde(default)]
    option_values: Option<Value>,
    #[serde(default)]
    base_unit_id: Option<Uuid>,
    #[serde(default)]
    status: Option<String>,
}

async fn create_variant(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Json(b): Json<VariantBody>,
) -> Result<(StatusCode, Json<ProductVariant>), ApiError> {
    let option_values = b.option_values.unwrap_or_else(|| json!({}));
    let v = catalog::create_variant(
        &s.pool,
        id,
        &b.sku,
        &option_values,
        b.base_unit_id,
        b.status.as_deref(),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(v)))
}

async fn list_variants(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ProductVariant>>, ApiError> {
    if catalog::get_product(&s.pool, id).await?.is_none() {
        return Err(not_found("product not found"));
    }
    Ok(Json(catalog::list_variants(&s.pool, id).await?))
}

fn not_found(msg: &str) -> ApiError {
    ApiError(StatusCode::NOT_FOUND, msg.to_string())
}
