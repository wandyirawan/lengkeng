//! Halaman console katalog: produk (list/search/paging, tambah, detail +
//! tambah varian + arsip) dan halaman referensi kategori/UoM/lokasi.
//! Semua mutasi memanggil `domain::catalog` yang sama dengan API JSON —
//! termasuk outbox event dalam tx yang sama — lalu redirect PRG. Error
//! domain me-render ulang form dengan pesan manusiawi (`human_error`),
//! nilai input dipertahankan, status HTTP mengikuti pemetaan API.

use axum::Form;
use axum::Router;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum_extra::extract::CookieJar;
use pomace::auth::Claims;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::console::Identity;
use crate::console::views::{
    Notice, OptionRow, ProductDetailPage, ProductFormPage, ProductListPage, ProductRow, RefRow,
    ReferencePage, VariantRow,
};
use crate::db::catalog::{Category, Product, ProductVariant, UnitOfMeasure};
use crate::domain::catalog::{self, DomainError, MAX_LIMIT, ProductUpdate};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/console", get(root_redirect))
        .route("/console/products", get(list_products).post(create_product))
        .route("/console/products/new", get(product_form))
        .route("/console/products/{id}", get(product_detail))
        .route("/console/products/{id}/variants", post(create_variant))
        .route("/console/products/{id}/archive", post(archive_product))
        .route("/console/categories", get(categories).post(create_category))
        .route("/console/units-of-measure", get(units).post(create_unit))
        .route("/console/locations", get(locations).post(create_location))
}

async fn root_redirect() -> Redirect {
    Redirect::to("/console/products")
}

/// Query bersama semua halaman list console: search/filter/paging Fase A
/// plus notice `?ok=`. Semua string supaya parse manual bisa membalas
/// halaman error manusiawi, bukan rejection ekstraktor.
#[derive(Debug, Default, Deserialize)]
struct PageQuery {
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
    #[serde(default)]
    ok: Option<String>,
}

fn notice(query: &PageQuery) -> Option<Notice> {
    query.ok.as_ref().map(|text| Notice {
        ok: true,
        text: text.clone(),
    })
}

/// (limit, offset) tervalidasi domain; None = default, di luar rentang =
/// pesan manusiawi. Batasnya tetap `normalize_page` (maks 200).
fn parse_page(query: &PageQuery) -> Result<(i64, i64), String> {
    let parse = |raw: &Option<String>, field: &str| -> Result<Option<i64>, String> {
        match raw.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => Ok(None),
            Some(s) => s
                .parse::<i64>()
                .map(Some)
                .map_err(|_| format!("{field} harus bilangan bulat.")),
        }
    };
    let limit = parse(&query.limit, "Limit")?;
    let offset = parse(&query.offset, "Offset")?;
    catalog::normalize_page(limit, offset)
        .map_err(|_| format!("Limit harus antara 1 dan {MAX_LIMIT}, offset tidak boleh negatif."))
}

fn claims_of(c: &Option<Extension<Claims>>) -> Option<&Claims> {
    c.as_ref().map(|Extension(claims)| claims)
}

/// Respons halaman HTML dengan cookie CSRF terpasang (token sama dengan
/// yang tertulis di hidden field form halaman ini).
fn respond(
    jar: CookieJar,
    state: &AppState,
    token: &str,
    status: StatusCode,
    body: String,
) -> Response {
    let _ = jar;
    (
        status,
        axum::http::HeaderMap::from_iter([(
            axum::http::header::SET_COOKIE,
            crate::console::csrf_cookie(token, crate::console::cookie_secure(state))
                .to_string()
                .parse()
                .expect("cookie csrf selalu valid"),
        )]),
        axum::response::Html(body),
    )
        .into_response()
}

/// Halaman error manusiawi dari DomainError (status dari `human_error`).
fn domain_error_response(
    jar: CookieJar,
    state: &AppState,
    token: &str,
    err: &DomainError,
) -> Response {
    let (status, message) = crate::console::human_error(err);
    let page = crate::console::views::ErrorPage {
        title: "Data tidak bisa disimpan",
        message,
    };
    match crate::console::render(page) {
        Ok(html) => respond(jar, state, token, status, html.0),
        Err(resp) => resp,
    }
}

fn bad_request_response(jar: CookieJar, state: &AppState, token: &str, message: &str) -> Response {
    domain_error_response(
        jar,
        state,
        token,
        &DomainError::InvalidPagination(message.to_string()),
    )
}

async fn load_categories(pool: &sqlx::PgPool) -> Result<Vec<Category>, DomainError> {
    catalog::list_categories(pool, None, Some(MAX_LIMIT), Some(0)).await
}

fn category_options(categories: &[Category]) -> Vec<OptionRow> {
    categories
        .iter()
        .map(|c| OptionRow {
            id: c.id.to_string(),
            label: format!("{} ({})", c.name, c.slug),
        })
        .collect()
}

fn category_name(categories: &[Category], id: Option<Uuid>) -> &str {
    match id {
        Some(wanted) => categories
            .iter()
            .find(|c| c.id == wanted)
            .map(|c| c.name.as_str())
            .unwrap_or("(kategori tidak ditemukan)"),
        None => "—",
    }
}

async fn load_units(pool: &sqlx::PgPool) -> Result<Vec<UnitOfMeasure>, DomainError> {
    catalog::list_units(pool, None, Some(MAX_LIMIT), Some(0)).await
}

fn unit_options(units: &[UnitOfMeasure]) -> Vec<OptionRow> {
    units
        .iter()
        .map(|u| OptionRow {
            id: u.id.to_string(),
            label: format!("{} ({})", u.name, u.code),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Produk: list, form tambah, detail
// ---------------------------------------------------------------------------

async fn list_products(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Query(query): Query<PageQuery>,
) -> Response {
    let token = crate::console::csrf_token(&jar);
    let idn = crate::console::identity(&state, claims_of(&claims));
    let (limit, offset) = match parse_page(&query) {
        Ok(v) => v,
        Err(msg) => return bad_request_response(jar, &state, &token, &msg),
    };
    let category_filter = match query
        .category_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => None,
        Some(raw) => match Uuid::parse_str(raw) {
            Ok(id) => Some(id),
            Err(_) => {
                return bad_request_response(
                    jar,
                    &state,
                    &token,
                    "Kategori pada filter tidak valid.",
                );
            }
        },
    };
    let products = match catalog::list_products(
        &state.pool,
        query.q.clone(),
        query.status.clone().filter(|s| !s.trim().is_empty()),
        category_filter,
        Some(limit),
        Some(offset),
    )
    .await
    {
        Ok(p) => p,
        Err(err) => return domain_error_response(jar, &state, &token, &err),
    };
    let categories = match load_categories(&state.pool).await {
        Ok(c) => c,
        Err(err) => return domain_error_response(jar, &state, &token, &err),
    };
    let page = ProductListPage {
        csrf: token.clone(),
        user_email: idn.email.clone(),
        can_write: idn.can_write,
        iam_mode: idn.iam_mode,
        notice: notice(&query),
        rows: products
            .iter()
            .map(|p| ProductRow {
                id: p.id.to_string(),
                name: p.name.clone(),
                slug: p.slug.clone(),
                category_name: category_name(&categories, p.category_id).to_string(),
                status: p.status.clone(),
            })
            .collect(),
        categories: category_options(&categories),
        q: query.q.clone().unwrap_or_default(),
        status: query.status.clone().unwrap_or_default(),
        category_id: query.category_id.clone().unwrap_or_default(),
        limit,
        offset,
        // Tanpa query count di domain: halaman penuh = kemungkinan ada lanjut.
        has_next: products.len() as i64 == limit,
    };
    match crate::console::render(page) {
        Ok(html) => respond(jar, &state, &token, StatusCode::OK, html.0),
        Err(resp) => resp,
    }
}

#[allow(clippy::too_many_arguments)]
fn product_form_page(
    idn: &Identity,
    token: &str,
    error: Option<String>,
    name: &str,
    slug: &str,
    category_id: &str,
    status: &str,
    categories: &[Category],
) -> ProductFormPage {
    ProductFormPage {
        csrf: token.to_string(),
        user_email: idn.email.clone(),
        can_write: idn.can_write,
        iam_mode: idn.iam_mode,
        notice: None,
        error,
        name: name.to_string(),
        slug: slug.to_string(),
        category_id: category_id.to_string(),
        status: if status.is_empty() {
            "draft".to_string()
        } else {
            status.to_string()
        },
        categories: category_options(categories),
    }
}

async fn product_form(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
) -> Response {
    let token = crate::console::csrf_token(&jar);
    let idn = crate::console::identity(&state, claims_of(&claims));
    let categories = match load_categories(&state.pool).await {
        Ok(c) => c,
        Err(err) => return domain_error_response(jar, &state, &token, &err),
    };
    let page = product_form_page(&idn, &token, None, "", "", "", "draft", &categories);
    match crate::console::render(page) {
        Ok(html) => respond(jar, &state, &token, StatusCode::OK, html.0),
        Err(resp) => resp,
    }
}

#[derive(Debug, Deserialize)]
struct ProductForm {
    name: String,
    slug: String,
    #[serde(default)]
    category_id: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    _csrf: String,
}

async fn create_product(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Form(form): Form<ProductForm>,
) -> Response {
    let token = crate::console::csrf_token(&jar);
    if !crate::console::csrf_matches(&jar, &form._csrf) {
        return crate::console::csrf_rejected(jar);
    }
    let idn = crate::console::identity(&state, claims_of(&claims));
    let categories = match load_categories(&state.pool).await {
        Ok(c) => c,
        Err(err) => return domain_error_response(jar, &state, &token, &err),
    };
    let rerender = |jar: CookieJar,
                    state: &AppState,
                    token: String,
                    status: StatusCode,
                    msg: String|
     -> Response {
        let page = product_form_page(
            &idn,
            &token,
            Some(msg),
            &form.name,
            &form.slug,
            &form.category_id,
            &form.status,
            &categories,
        );
        match crate::console::render(page) {
            Ok(html) => respond(jar, state, &token, status, html.0),
            Err(resp) => resp,
        }
    };
    let category_id = match form.category_id.trim() {
        "" => None,
        raw => match Uuid::parse_str(raw) {
            Ok(id) => Some(id),
            Err(_) => {
                return rerender(
                    jar,
                    &state,
                    token,
                    StatusCode::BAD_REQUEST,
                    "Kategori yang dipilih tidak valid. Pilih ulang dari daftar.".to_string(),
                );
            }
        },
    };
    let status = if form.status.trim().is_empty() {
        None
    } else {
        Some(form.status.trim())
    };
    match catalog::create_product(&state.pool, &form.name, &form.slug, category_id, status).await {
        Ok(p) => {
            let target = format!("/console/products/{}", p.id);
            redirect_ok(
                jar,
                &target,
                "Produk tersimpan. Tambahkan varian (SKU) pertamanya di bawah.",
            )
        }
        Err(err) => {
            let (status, msg) = crate::console::human_error(&err);
            rerender(jar, &state, token, status, msg)
        }
    }
}

fn redirect_ok(jar: CookieJar, target: &str, text: &str) -> Response {
    let sep = if target.contains('?') { '&' } else { '?' };
    let url = format!("{target}{sep}ok={}", crate::console::encode_component(text));
    (jar, Redirect::to(&url)).into_response()
}

// ---------------------------------------------------------------------------
// Detail produk + varian + arsip
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct VariantFormState {
    sku: String,
    option_values: String,
    base_unit_id: String,
    status: String,
}

struct DetailData {
    product: Product,
    variants: Vec<ProductVariant>,
    categories: Vec<Category>,
    units: Vec<UnitOfMeasure>,
}

async fn load_detail(pool: &sqlx::PgPool, id: Uuid) -> Result<DetailData, DomainError> {
    let product = catalog::get_product(pool, id)
        .await?
        .ok_or(DomainError::ProductNotFound)?;
    Ok(DetailData {
        variants: catalog::list_variants(pool, id).await?,
        categories: load_categories(pool).await?,
        units: load_units(pool).await?,
        product,
    })
}

fn detail_page(
    idn: &Identity,
    token: &str,
    notice: Option<Notice>,
    error: Option<String>,
    data: &DetailData,
    form: &VariantFormState,
) -> ProductDetailPage {
    let p = &data.product;
    ProductDetailPage {
        csrf: token.to_string(),
        user_email: idn.email.clone(),
        can_write: idn.can_write,
        iam_mode: idn.iam_mode,
        notice,
        error,
        product_id: p.id.to_string(),
        product_name: p.name.clone(),
        product_slug: p.slug.clone(),
        product_status: p.status.clone(),
        category_name: category_name(&data.categories, p.category_id).to_string(),
        variants: data
            .variants
            .iter()
            .map(|v| VariantRow {
                sku: v.sku.clone(),
                options_text: serde_json::to_string(&v.option_values)
                    .unwrap_or_else(|_| v.option_values.to_string()),
                unit_label: match v.base_unit_id {
                    None => "—".to_string(),
                    Some(wanted) => data
                        .units
                        .iter()
                        .find(|u| u.id == wanted)
                        .map(|u| format!("{} ({})", u.name, u.code))
                        .unwrap_or_else(|| "(satuan tidak ditemukan)".to_string()),
                },
                status: v.status.clone(),
            })
            .collect(),
        units: unit_options(&data.units),
        form_sku: form.sku.clone(),
        form_option_values: form.option_values.clone(),
        form_base_unit_id: form.base_unit_id.clone(),
        form_status: if form.status.is_empty() {
            "draft".to_string()
        } else {
            form.status.clone()
        },
    }
}

async fn product_detail(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Path(id): Path<Uuid>,
    Query(query): Query<PageQuery>,
) -> Response {
    let token = crate::console::csrf_token(&jar);
    let idn = crate::console::identity(&state, claims_of(&claims));
    match load_detail(&state.pool, id).await {
        Ok(data) => {
            let page = detail_page(
                &idn,
                &token,
                notice(&query),
                None,
                &data,
                &VariantFormState::default(),
            );
            match crate::console::render(page) {
                Ok(html) => respond(jar, &state, &token, StatusCode::OK, html.0),
                Err(resp) => resp,
            }
        }
        Err(err) => domain_error_response(jar, &state, &token, &err),
    }
}

#[derive(Debug, Deserialize)]
struct VariantForm {
    sku: String,
    #[serde(default)]
    option_values: String,
    #[serde(default)]
    base_unit_id: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    _csrf: String,
}

#[allow(clippy::too_many_arguments)]
async fn rerender_detail(
    jar: CookieJar,
    state: &AppState,
    token: &str,
    idn: &Identity,
    id: Uuid,
    status: StatusCode,
    msg: String,
    form: &VariantFormState,
) -> Response {
    match load_detail(&state.pool, id).await {
        Ok(data) => {
            let page = detail_page(idn, token, None, Some(msg), &data, form);
            match crate::console::render(page) {
                Ok(html) => respond(jar, state, token, status, html.0),
                Err(resp) => resp,
            }
        }
        Err(err) => domain_error_response(jar, state, token, &err),
    }
}

async fn create_variant(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Path(id): Path<Uuid>,
    Form(form): Form<VariantForm>,
) -> Response {
    let token = crate::console::csrf_token(&jar);
    if !crate::console::csrf_matches(&jar, &form._csrf) {
        return crate::console::csrf_rejected(jar);
    }
    let idn = crate::console::identity(&state, claims_of(&claims));
    let state_form = VariantFormState {
        sku: form.sku.clone(),
        option_values: form.option_values.clone(),
        base_unit_id: form.base_unit_id.clone(),
        status: form.status.clone(),
    };

    let option_values =
        match form.option_values.trim() {
            "" => json!({}),
            raw => match serde_json::from_str::<serde_json::Value>(raw) {
                Ok(v) => v,
                Err(_) => return rerender_detail(
                    jar,
                    &state,
                    &token,
                    &idn,
                    id,
                    StatusCode::BAD_REQUEST,
                    "Pilihan varian bukan JSON yang valid. Contoh yang benar: {\"ukuran\":\"M\"}."
                        .to_string(),
                    &state_form,
                )
                .await,
            },
        };
    let base_unit_id = match form.base_unit_id.trim() {
        "" => None,
        raw => match Uuid::parse_str(raw) {
            Ok(v) => Some(v),
            Err(_) => {
                return rerender_detail(
                    jar,
                    &state,
                    &token,
                    &idn,
                    id,
                    StatusCode::BAD_REQUEST,
                    "Satuan yang dipilih tidak valid. Pilih ulang dari daftar.".to_string(),
                    &state_form,
                )
                .await;
            }
        },
    };
    let status = if form.status.trim().is_empty() {
        None
    } else {
        Some(form.status.trim())
    };
    match catalog::create_variant(
        &state.pool,
        id,
        &form.sku,
        &option_values,
        base_unit_id,
        status,
    )
    .await
    {
        Ok(_) => redirect_ok(
            jar,
            &format!("/console/products/{id}"),
            "Varian tersimpan. SKU ini sekarang tetap dan tidak bisa diubah.",
        ),
        Err(err) => {
            let (status, msg) = crate::console::human_error(&err);
            rerender_detail(jar, &state, &token, &idn, id, status, msg, &state_form).await
        }
    }
}

#[derive(Debug, Deserialize)]
struct CsrfForm {
    #[serde(default)]
    _csrf: String,
}

async fn archive_product(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Path(id): Path<Uuid>,
    Form(form): Form<CsrfForm>,
) -> Response {
    let token = crate::console::csrf_token(&jar);
    if !crate::console::csrf_matches(&jar, &form._csrf) {
        return crate::console::csrf_rejected(jar);
    }
    let idn = crate::console::identity(&state, claims_of(&claims));
    let upd = ProductUpdate {
        name: None,
        slug: None,
        category_id: None,
        status: Some("archived".to_string()),
    };
    match catalog::update_product(&state.pool, id, &upd).await {
        Ok(_) => redirect_ok(
            jar,
            &format!("/console/products/{id}"),
            "Produk diarsipkan. SKU dan variannya tetap tersimpan untuk penelusuran.",
        ),
        Err(err) => {
            let (status, msg) = crate::console::human_error(&err);
            rerender_detail(
                jar,
                &state,
                &token,
                &idn,
                id,
                status,
                msg,
                &VariantFormState::default(),
            )
            .await
        }
    }
}

// ---------------------------------------------------------------------------
// Halaman referensi: kategori / UoM / lokasi (satu template generik)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum RefKind {
    Category,
    Unit,
    Location,
}

impl RefKind {
    fn title(&self) -> &'static str {
        match self {
            Self::Category => "Kategori",
            Self::Unit => "Satuan (UoM)",
            Self::Location => "Lokasi",
        }
    }
    fn title_lower(&self) -> &'static str {
        match self {
            Self::Category => "kategori",
            Self::Unit => "satuan",
            Self::Location => "lokasi",
        }
    }
    fn description(&self) -> &'static str {
        match self {
            Self::Category => {
                "Pengelompokan produk. Slug dipakai sebagai pengenal stabil antar sistem."
            }
            Self::Unit => {
                "Unit of measure untuk satuan dasar varian, misalnya pcs atau kg. Kode harus unik."
            }
            Self::Location => {
                "Lokasi fisik/penyimpanan yang dikenal sistem stok (salak). Kode harus unik."
            }
        }
    }
    fn action(&self) -> &'static str {
        match self {
            Self::Category => "/console/categories",
            Self::Unit => "/console/units-of-measure",
            Self::Location => "/console/locations",
        }
    }
    fn key_label(&self) -> &'static str {
        match self {
            Self::Category => "Slug",
            Self::Unit | Self::Location => "Kode",
        }
    }
    fn key_name(&self) -> &'static str {
        match self {
            Self::Category => "slug",
            Self::Unit | Self::Location => "code",
        }
    }
    async fn list(
        &self,
        pool: &sqlx::PgPool,
        q: Option<String>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<RefRow>, DomainError> {
        match self {
            Self::Category => Ok(catalog::list_categories(pool, q, Some(limit), Some(offset))
                .await?
                .into_iter()
                .map(|c| RefRow {
                    label: c.slug,
                    name: c.name,
                })
                .collect()),
            Self::Unit => Ok(catalog::list_units(pool, q, Some(limit), Some(offset))
                .await?
                .into_iter()
                .map(|u| RefRow {
                    label: u.code,
                    name: u.name,
                })
                .collect()),
            Self::Location => Ok(catalog::list_locations(pool, q, Some(limit), Some(offset))
                .await?
                .into_iter()
                .map(|l| RefRow {
                    label: l.code,
                    name: l.name,
                })
                .collect()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn reference_page(
    kind: RefKind,
    idn: &Identity,
    token: &str,
    notice: Option<Notice>,
    error: Option<String>,
    rows: Vec<RefRow>,
    q: &str,
    limit: i64,
    offset: i64,
    form_key: &str,
    form_name: &str,
) -> ReferencePage {
    let has_next = rows.len() as i64 == limit;
    ReferencePage {
        csrf: token.to_string(),
        user_email: idn.email.clone(),
        can_write: idn.can_write,
        iam_mode: idn.iam_mode,
        notice,
        error,
        title: kind.title(),
        title_lower: kind.title_lower(),
        description: kind.description(),
        action: kind.action(),
        key_label: kind.key_label(),
        key_name: kind.key_name(),
        rows,
        q: q.to_string(),
        limit,
        offset,
        has_next,
        form_key: form_key.to_string(),
        form_name: form_name.to_string(),
    }
}

async fn reference_list(
    kind: RefKind,
    state: &AppState,
    jar: CookieJar,
    claims: &Option<Extension<Claims>>,
    query: &PageQuery,
) -> Response {
    let token = crate::console::csrf_token(&jar);
    let idn = crate::console::identity(state, claims_of(claims));
    let (limit, offset) = match parse_page(query) {
        Ok(v) => v,
        Err(msg) => return bad_request_response(jar, state, &token, &msg),
    };
    match kind.list(&state.pool, query.q.clone(), limit, offset).await {
        Ok(rows) => {
            let page = reference_page(
                kind,
                &idn,
                &token,
                notice(query),
                None,
                rows,
                query.q.as_deref().unwrap_or_default(),
                limit,
                offset,
                "",
                "",
            );
            match crate::console::render(page) {
                Ok(html) => respond(jar, state, &token, StatusCode::OK, html.0),
                Err(resp) => resp,
            }
        }
        Err(err) => domain_error_response(jar, state, &token, &err),
    }
}

#[derive(Debug, Deserialize)]
struct ReferenceForm {
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    code: Option<String>,
    name: String,
    #[serde(default)]
    _csrf: String,
}

async fn reference_create(
    kind: RefKind,
    state: &AppState,
    jar: CookieJar,
    claims: &Option<Extension<Claims>>,
    form: &ReferenceForm,
) -> Response {
    let token = crate::console::csrf_token(&jar);
    if !crate::console::csrf_matches(&jar, &form._csrf) {
        return crate::console::csrf_rejected(jar);
    }
    let idn = crate::console::identity(state, claims_of(claims));
    let key = match kind {
        RefKind::Category => form.slug.clone().unwrap_or_default(),
        _ => form.code.clone().unwrap_or_default(),
    };
    let created = match kind {
        RefKind::Category => catalog::create_category(&state.pool, &key, &form.name)
            .await
            .map(|_| ()),
        RefKind::Unit => catalog::create_unit(&state.pool, &key, &form.name)
            .await
            .map(|_| ()),
        RefKind::Location => catalog::create_location(&state.pool, &key, &form.name)
            .await
            .map(|_| ()),
    };
    match created {
        Ok(()) => redirect_ok(
            jar,
            kind.action(),
            &format!("{} \"{}\" tersimpan.", kind.title(), key),
        ),
        Err(err) => {
            let (status, msg) = crate::console::human_error(&err);
            let (limit, offset) = (catalog::DEFAULT_LIMIT, 0);
            match kind.list(&state.pool, None, limit, offset).await {
                Ok(rows) => {
                    let page = reference_page(
                        kind,
                        &idn,
                        &token,
                        None,
                        Some(msg),
                        rows,
                        "",
                        limit,
                        offset,
                        &key,
                        &form.name,
                    );
                    match crate::console::render(page) {
                        Ok(html) => respond(jar, state, &token, status, html.0),
                        Err(resp) => resp,
                    }
                }
                Err(_) => domain_error_response(jar, state, &token, &err),
            }
        }
    }
}

async fn categories(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Query(query): Query<PageQuery>,
) -> Response {
    reference_list(RefKind::Category, &state, jar, &claims, &query).await
}
async fn units(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Query(query): Query<PageQuery>,
) -> Response {
    reference_list(RefKind::Unit, &state, jar, &claims, &query).await
}
async fn locations(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Query(query): Query<PageQuery>,
) -> Response {
    reference_list(RefKind::Location, &state, jar, &claims, &query).await
}
async fn create_category(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Form(form): Form<ReferenceForm>,
) -> Response {
    reference_create(RefKind::Category, &state, jar, &claims, &form).await
}
async fn create_unit(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Form(form): Form<ReferenceForm>,
) -> Response {
    reference_create(RefKind::Unit, &state, jar, &claims, &form).await
}
async fn create_location(
    State(state): State<AppState>,
    jar: CookieJar,
    claims: Option<Extension<Claims>>,
    Form(form): Form<ReferenceForm>,
) -> Response {
    reference_create(RefKind::Location, &state, jar, &claims, &form).await
}
