//! Struct template askama untuk console. Setiap struct membawa field
//! layout (`csrf`, `user_email`, `can_write`, `notice`) + data halamannya.
//! `can_write` hanya UX (menyembunyikan form/tombol); penegakan sebenarnya
//! tetap registry pomace `lengkeng.master.write` di layer route.

use askama::Template;

/// Notifikasi hasil aksi, dibawa lewat query `?ok=` setelah redirect PRG.
pub struct Notice {
    pub ok: bool,
    pub text: String,
}

/// Halaman login. Di mode dev (`dev_open`) form diganti penjelasan.
#[derive(Template)]
#[template(path = "login.html")]
pub struct LoginPage {
    pub csrf: String,
    pub email: String,
    pub error: Option<String>,
    pub next: String,
    pub dev_open: bool,
}

/// Halaman error berdiri sendiri, tanpa sidebar.
#[derive(Template)]
#[template(path = "error.html")]
pub struct ErrorPage {
    pub title: &'static str,
    pub message: String,
}

/// Opsi `<select>`: id untuk value, label untuk tampilan.
pub struct OptionRow {
    pub id: String,
    pub label: String,
}

pub struct ProductRow {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub category_name: String,
    pub status: String,
}

#[derive(Template)]
#[template(path = "products/list.html")]
pub struct ProductListPage {
    pub csrf: String,
    pub user_email: String,
    pub can_write: bool,
    pub iam_mode: bool,
    pub notice: Option<Notice>,
    pub rows: Vec<ProductRow>,
    pub categories: Vec<OptionRow>,
    pub q: String,
    pub status: String,
    pub category_id: String,
    pub limit: i64,
    pub offset: i64,
    pub has_next: bool,
}

impl ProductListPage {
    pub fn has_prev(&self) -> bool {
        self.offset > 0
    }
    pub fn prev_offset(&self) -> i64 {
        (self.offset - self.limit).max(0)
    }
    pub fn next_offset(&self) -> i64 {
        self.offset + self.limit
    }
}

#[derive(Template)]
#[template(path = "products/form.html")]
pub struct ProductFormPage {
    pub csrf: String,
    pub user_email: String,
    pub can_write: bool,
    pub iam_mode: bool,
    pub notice: Option<Notice>,
    pub error: Option<String>,
    pub name: String,
    pub slug: String,
    pub category_id: String,
    pub status: String,
    pub categories: Vec<OptionRow>,
}

pub struct VariantRow {
    pub sku: String,
    pub options_text: String,
    pub unit_label: String,
    pub status: String,
}

#[derive(Template)]
#[template(path = "products/detail.html")]
pub struct ProductDetailPage {
    pub csrf: String,
    pub user_email: String,
    pub can_write: bool,
    pub iam_mode: bool,
    pub notice: Option<Notice>,
    pub error: Option<String>,
    pub product_id: String,
    pub product_name: String,
    pub product_slug: String,
    pub product_status: String,
    pub category_name: String,
    pub variants: Vec<VariantRow>,
    pub units: Vec<OptionRow>,
    /// Nilai form tambah-varian yang dipertahankan saat error.
    pub form_sku: String,
    pub form_option_values: String,
    pub form_base_unit_id: String,
    pub form_status: String,
}

pub struct RefRow {
    pub label: String,
    pub name: String,
}

#[derive(Template)]
#[template(path = "reference.html")]
pub struct ReferencePage {
    pub csrf: String,
    pub user_email: String,
    pub can_write: bool,
    pub iam_mode: bool,
    pub notice: Option<Notice>,
    pub error: Option<String>,
    pub title: &'static str,
    pub title_lower: &'static str,
    pub description: &'static str,
    /// Aksi form create + pencarian: path list halaman ini sendiri.
    pub action: &'static str,
    pub key_label: &'static str,
    /// Nama field form: `slug` (kategori) atau `code` (UoM/lokasi).
    pub key_name: &'static str,
    pub rows: Vec<RefRow>,
    pub q: String,
    pub limit: i64,
    pub offset: i64,
    pub has_next: bool,
    pub form_key: String,
    pub form_name: String,
}

impl ReferencePage {
    pub fn has_prev(&self) -> bool {
        self.offset > 0
    }
    pub fn prev_offset(&self) -> i64 {
        (self.offset - self.limit).max(0)
    }
    pub fn next_offset(&self) -> i64 {
        self.offset + self.limit
    }
}
