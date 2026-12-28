//! Use-case master lite. Setiap mutasi produk/varian menulis baris outbox
//! di transaksi yang sama. SKU (di varian) hanya bisa dibuat, tidak pernah
//! diubah — tidak ada fungsi update varian di modul ini.

use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::db::catalog::{self, Category, Location, Product, ProductVariant, UnitOfMeasure};

#[derive(Debug)]
pub enum DomainError {
    InvalidSlug(String),
    EmptyField(&'static str),
    InvalidStatus(String),
    InvalidOptionValues,
    DuplicateSku(String),
    DuplicateSlug(String),
    DuplicateCode(String),
    CategoryNotFound,
    ProductNotFound,
    UnitNotFound,
    Database(sqlx::Error),
}

impl std::fmt::Display for DomainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSlug(s) => write!(f, "bukan slug lowercase valid: {s:?}"),
            Self::EmptyField(k) => write!(f, "{k} tidak boleh kosong"),
            Self::InvalidStatus(s) => {
                write!(f, "status tidak valid: {s:?} (draft|active|archived)")
            }
            Self::InvalidOptionValues => write!(f, "option_values harus JSON object"),
            Self::DuplicateSku(s) => write!(f, "sku sudah dipakai: {s}"),
            Self::DuplicateSlug(s) => write!(f, "slug sudah dipakai: {s}"),
            Self::DuplicateCode(c) => write!(f, "code sudah dipakai: {c}"),
            Self::CategoryNotFound => write!(f, "category not found"),
            Self::ProductNotFound => write!(f, "product not found"),
            Self::UnitNotFound => write!(f, "unit of measure not found"),
            Self::Database(e) => write!(f, "db: {e}"),
        }
    }
}

impl std::error::Error for DomainError {}
impl From<sqlx::Error> for DomainError {
    fn from(e: sqlx::Error) -> Self {
        Self::Database(e)
    }
}

pub fn normalize_slug(s: &str) -> Result<String, DomainError> {
    let s = s.trim().to_lowercase();
    let sah = !s.is_empty()
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.split('-')
            .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric()));
    if sah {
        Ok(s)
    } else {
        Err(DomainError::InvalidSlug(s))
    }
}

/// Normalisasi SKU = slug yang sama persis dengan salak.
pub fn normalize_sku(sku: &str) -> Result<String, DomainError> {
    normalize_slug(sku)
}

fn require(value: &str, field: &'static str) -> Result<String, DomainError> {
    let v = value.trim();
    if v.is_empty() {
        Err(DomainError::EmptyField(field))
    } else {
        Ok(v.to_string())
    }
}

pub fn validate_status(status: &str) -> Result<String, DomainError> {
    let s = status.trim().to_lowercase();
    if ["draft", "active", "archived"].contains(&s.as_str()) {
        Ok(s)
    } else {
        Err(DomainError::InvalidStatus(s))
    }
}

fn classify_unique(err: sqlx::Error, value: &str) -> DomainError {
    if let Some(db) = err.as_database_error() {
        if db.code().is_some_and(|c| c == "23505") {
            let constraint = db.constraint().unwrap_or("");
            return if constraint.contains("product_variants_sku") {
                DomainError::DuplicateSku(value.to_string())
            } else if constraint.contains("products_slug") || constraint.contains("categories_slug")
            {
                DomainError::DuplicateSlug(value.to_string())
            } else {
                DomainError::DuplicateCode(value.to_string())
            };
        }
        if db.code().is_some_and(|c| c == "23503") {
            let constraint = db.constraint().unwrap_or("");
            return if constraint.contains("category") {
                DomainError::CategoryNotFound
            } else if constraint.contains("product_id") {
                DomainError::ProductNotFound
            } else {
                DomainError::UnitNotFound
            };
        }
    }
    DomainError::Database(err)
}

pub async fn create_category(
    pool: &PgPool,
    slug: &str,
    name: &str,
) -> Result<Category, DomainError> {
    let slug = normalize_slug(slug)?;
    let name = require(name, "name")?;
    catalog::insert_category(pool, &slug, &name)
        .await
        .map_err(|e| classify_unique(e, &slug))
}

pub async fn list_categories(pool: &PgPool) -> Result<Vec<Category>, DomainError> {
    Ok(catalog::list_categories(pool).await?)
}

pub async fn create_unit(
    pool: &PgPool,
    code: &str,
    name: &str,
) -> Result<UnitOfMeasure, DomainError> {
    let code = require(code, "code")?;
    let name = require(name, "name")?;
    catalog::insert_unit(pool, &code, &name)
        .await
        .map_err(|e| classify_unique(e, &code))
}

pub async fn list_units(pool: &PgPool) -> Result<Vec<UnitOfMeasure>, DomainError> {
    Ok(catalog::list_units(pool).await?)
}

pub async fn create_location(
    pool: &PgPool,
    code: &str,
    name: &str,
) -> Result<Location, DomainError> {
    let code = require(code, "code")?;
    let name = require(name, "name")?;
    catalog::insert_location(pool, &code, &name)
        .await
        .map_err(|e| classify_unique(e, &code))
}

pub async fn list_locations(pool: &PgPool) -> Result<Vec<Location>, DomainError> {
    Ok(catalog::list_locations(pool).await?)
}

pub async fn create_product(
    pool: &PgPool,
    name: &str,
    slug: &str,
    category_id: Option<Uuid>,
    status: Option<&str>,
) -> Result<Product, DomainError> {
    let name = require(name, "name")?;
    let slug = normalize_slug(slug)?;
    let status = validate_status(status.unwrap_or("draft"))?;
    let mut tx = pool.begin().await?;
    let product = catalog::insert_product(&mut *tx, &name, &slug, category_id, &status)
        .await
        .map_err(|e| classify_unique(e, &slug))?;
    crate::events::enqueue_product_created(&mut *tx, &product).await?;
    tx.commit().await?;
    Ok(product)
}

pub struct ProductUpdate {
    pub name: Option<String>,
    pub slug: Option<String>,
    /// `Some(None)` = kosongkan kategori; `None` = biarkan.
    pub category_id: Option<Option<Uuid>>,
    pub status: Option<String>,
}

pub async fn update_product(
    pool: &PgPool,
    id: Uuid,
    upd: &ProductUpdate,
) -> Result<Product, DomainError> {
    let current = catalog::product_by_id(pool, id)
        .await?
        .ok_or(DomainError::ProductNotFound)?;
    let name = match &upd.name {
        Some(n) => require(n, "name")?,
        None => current.name.clone(),
    };
    let slug = match &upd.slug {
        Some(s) => normalize_slug(s)?,
        None => current.slug.clone(),
    };
    let status = match &upd.status {
        Some(s) => validate_status(s)?,
        None => current.status.clone(),
    };
    let (category_id, clear) = match &upd.category_id {
        Some(Some(c)) => (Some(*c), false),
        Some(None) => (None, true),
        None => (current.category_id, false),
    };
    let mut tx = pool.begin().await?;
    let product = catalog::update_product(&mut *tx, id, &name, &slug, category_id, clear, &status)
        .await
        .map_err(|e| classify_unique(e, &slug))?;
    crate::events::enqueue_product_updated(&mut *tx, &product).await?;
    tx.commit().await?;
    Ok(product)
}

pub async fn get_product(pool: &PgPool, id: Uuid) -> Result<Option<Product>, DomainError> {
    Ok(catalog::product_by_id(pool, id).await?)
}

pub async fn list_products(pool: &PgPool) -> Result<Vec<Product>, DomainError> {
    Ok(catalog::list_products(pool).await?)
}

pub async fn list_variants(
    pool: &PgPool,
    product_id: Uuid,
) -> Result<Vec<ProductVariant>, DomainError> {
    Ok(catalog::list_variants_by_product(pool, product_id).await?)
}

pub async fn create_variant(
    pool: &PgPool,
    product_id: Uuid,
    sku: &str,
    option_values: &Value,
    base_unit_id: Option<Uuid>,
    status: Option<&str>,
) -> Result<ProductVariant, DomainError> {
    let sku = normalize_sku(sku)?;
    if !option_values.is_object() {
        return Err(DomainError::InvalidOptionValues);
    }
    let status = validate_status(status.unwrap_or("draft"))?;
    let mut tx = pool.begin().await?;
    let variant = catalog::insert_variant(
        &mut *tx,
        product_id,
        &sku,
        option_values,
        base_unit_id,
        &status,
    )
    .await
    .map_err(|e| classify_unique(e, &sku))?;
    crate::events::enqueue_variant_created(&mut *tx, &variant).await?;
    tx.commit().await?;
    Ok(variant)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sku_dinormalisasi_ke_slug_lowercase() {
        assert_eq!(normalize_sku(" Kaos-Polo-01 ").unwrap(), "kaos-polo-01");
        assert!(normalize_sku("kaos merah").is_err());
        assert!(normalize_sku("-x").is_err());
        assert!(normalize_sku("").is_err());
    }
}
