//! Query master lite: categories, units_of_measure, locations, products,
//! product_variants. Hanya SQL + tipe — tidak ada logika bisnis/event di sini
//! (event dienqueue domain dalam tx yang sama).

use serde_json::Value;
use sqlx::PgExecutor;
use uuid::Uuid;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Category {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: time::OffsetDateTime,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UnitOfMeasure {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: time::OffsetDateTime,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Location {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: time::OffsetDateTime,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Product {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub category_id: Option<Uuid>,
    pub status: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: time::OffsetDateTime,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ProductVariant {
    pub id: Uuid,
    pub product_id: Uuid,
    pub sku: String,
    pub option_values: Value,
    pub base_unit_id: Option<Uuid>,
    pub status: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: time::OffsetDateTime,
}

// ---- categories / units / locations ----

pub async fn insert_category(
    exec: impl PgExecutor<'_>,
    slug: &str,
    name: &str,
) -> Result<Category, sqlx::Error> {
    sqlx::query_as!(
        Category,
        r#"
        INSERT INTO categories (slug, name) VALUES ($1, $2)
        RETURNING id, slug, name, created_at, updated_at
        "#,
        slug,
        name,
    )
    .fetch_one(exec)
    .await
}

/// Escape karakter khusus `LIKE` (`\`, `%`, `_`) supaya `q` dicari
/// harfiah, lalu bungkus `%…%` untuk pencarian substring case-insensitive.
fn like_pattern(q: Option<&str>) -> Option<String> {
    q.map(|s| {
        let escaped = s
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        format!("%{escaped}%")
    })
}

pub async fn list_categories(
    exec: impl PgExecutor<'_>,
    q: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<Category>, sqlx::Error> {
    let pattern = like_pattern(q);
    sqlx::query_as!(
        Category,
        r#"
        SELECT id, slug, name, created_at, updated_at FROM categories
        WHERE ($1::text IS NULL OR name ILIKE $1 ESCAPE '\' OR slug ILIKE $1 ESCAPE '\')
        ORDER BY name, id
        LIMIT $2 OFFSET $3
        "#,
        pattern,
        limit,
        offset,
    )
    .fetch_all(exec)
    .await
}

pub async fn insert_unit(
    exec: impl PgExecutor<'_>,
    code: &str,
    name: &str,
) -> Result<UnitOfMeasure, sqlx::Error> {
    sqlx::query_as!(
        UnitOfMeasure,
        r#"
        INSERT INTO units_of_measure (code, name) VALUES ($1, $2)
        RETURNING id, code, name, created_at, updated_at
        "#,
        code,
        name,
    )
    .fetch_one(exec)
    .await
}

pub async fn list_units(
    exec: impl PgExecutor<'_>,
    q: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<UnitOfMeasure>, sqlx::Error> {
    let pattern = like_pattern(q);
    sqlx::query_as!(
        UnitOfMeasure,
        r#"
        SELECT id, code, name, created_at, updated_at FROM units_of_measure
        WHERE ($1::text IS NULL OR name ILIKE $1 ESCAPE '\' OR code ILIKE $1 ESCAPE '\')
        ORDER BY code, id
        LIMIT $2 OFFSET $3
        "#,
        pattern,
        limit,
        offset,
    )
    .fetch_all(exec)
    .await
}

pub async fn insert_location(
    exec: impl PgExecutor<'_>,
    code: &str,
    name: &str,
) -> Result<Location, sqlx::Error> {
    sqlx::query_as!(
        Location,
        r#"
        INSERT INTO locations (code, name) VALUES ($1, $2)
        RETURNING id, code, name, created_at, updated_at
        "#,
        code,
        name,
    )
    .fetch_one(exec)
    .await
}

pub async fn list_locations(
    exec: impl PgExecutor<'_>,
    q: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<Location>, sqlx::Error> {
    let pattern = like_pattern(q);
    sqlx::query_as!(
        Location,
        r#"
        SELECT id, code, name, created_at, updated_at FROM locations
        WHERE ($1::text IS NULL OR name ILIKE $1 ESCAPE '\' OR code ILIKE $1 ESCAPE '\')
        ORDER BY code, id
        LIMIT $2 OFFSET $3
        "#,
        pattern,
        limit,
        offset,
    )
    .fetch_all(exec)
    .await
}

// ---- products ----

pub async fn insert_product(
    exec: impl PgExecutor<'_>,
    name: &str,
    slug: &str,
    category_id: Option<Uuid>,
    status: &str,
) -> Result<Product, sqlx::Error> {
    sqlx::query_as!(
        Product,
        r#"
        INSERT INTO products (name, slug, category_id, status) VALUES ($1, $2, $3, $4)
        RETURNING id, name, slug, category_id, status, created_at, updated_at
        "#,
        name,
        slug,
        category_id,
        status,
    )
    .fetch_one(exec)
    .await
}

pub async fn product_by_id(
    exec: impl PgExecutor<'_>,
    id: Uuid,
) -> Result<Option<Product>, sqlx::Error> {
    sqlx::query_as!(
        Product,
        r#"
        SELECT id, name, slug, category_id, status, created_at, updated_at
        FROM products WHERE id = $1
        "#,
        id,
    )
    .fetch_optional(exec)
    .await
}

pub async fn list_products(
    exec: impl PgExecutor<'_>,
    q: Option<&str>,
    status: Option<&str>,
    category_id: Option<Uuid>,
    limit: i64,
    offset: i64,
) -> Result<Vec<Product>, sqlx::Error> {
    let pattern = like_pattern(q);
    sqlx::query_as!(
        Product,
        r#"
        SELECT id, name, slug, category_id, status, created_at, updated_at
        FROM products
        WHERE ($1::text IS NULL OR name ILIKE $1 ESCAPE '\' OR slug ILIKE $1 ESCAPE '\')
          AND ($2::text IS NULL OR status = $2)
          AND ($3::uuid IS NULL OR category_id = $3)
        ORDER BY name, id
        LIMIT $4 OFFSET $5
        "#,
        pattern,
        status,
        category_id,
        limit,
        offset,
    )
    .fetch_all(exec)
    .await
}

/// Update produk — sengaja TIDAK menyentuh sku/varian apa pun.
pub async fn update_product(
    exec: impl PgExecutor<'_>,
    id: Uuid,
    name: &str,
    slug: &str,
    category_id: Option<Uuid>,
    clear_category: bool,
    status: &str,
) -> Result<Product, sqlx::Error> {
    sqlx::query_as!(
        Product,
        r#"
        UPDATE products
        SET name = $2, slug = $3,
            category_id = CASE WHEN $5 THEN NULL ELSE COALESCE($4, category_id) END,
            status = $6, updated_at = now()
        WHERE id = $1
        RETURNING id, name, slug, category_id, status, created_at, updated_at
        "#,
        id,
        name,
        slug,
        category_id,
        clear_category,
        status,
    )
    .fetch_one(exec)
    .await
}

// ---- variants ----

pub async fn insert_variant(
    exec: impl PgExecutor<'_>,
    product_id: Uuid,
    sku: &str,
    option_values: &Value,
    base_unit_id: Option<Uuid>,
    status: &str,
) -> Result<ProductVariant, sqlx::Error> {
    sqlx::query_as!(
        ProductVariant,
        r#"
        INSERT INTO product_variants (product_id, sku, option_values, base_unit_id, status)
        VALUES ($1, $2, $3, $4, $5)
        RETURNING id, product_id, sku, option_values AS "option_values: serde_json::Value",
                  base_unit_id, status, created_at, updated_at
        "#,
        product_id,
        sku,
        option_values,
        base_unit_id,
        status,
    )
    .fetch_one(exec)
    .await
}

pub async fn list_variants_by_product(
    exec: impl PgExecutor<'_>,
    product_id: Uuid,
) -> Result<Vec<ProductVariant>, sqlx::Error> {
    sqlx::query_as!(
        ProductVariant,
        r#"
        SELECT id, product_id, sku, option_values AS "option_values: serde_json::Value",
               base_unit_id, status, created_at, updated_at
        FROM product_variants WHERE product_id = $1 ORDER BY sku
        "#,
        product_id,
    )
    .fetch_all(exec)
    .await
}

pub async fn variant_by_sku(
    exec: impl PgExecutor<'_>,
    sku: &str,
) -> Result<Option<ProductVariant>, sqlx::Error> {
    sqlx::query_as!(
        ProductVariant,
        r#"
        SELECT id, product_id, sku, option_values AS "option_values: serde_json::Value",
               base_unit_id, status, created_at, updated_at
        FROM product_variants WHERE sku = $1
        "#,
        sku,
    )
    .fetch_optional(exec)
    .await
}
