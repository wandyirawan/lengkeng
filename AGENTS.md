# AGENTS.md — Lengkeng (Master Lite Rumman · Rust + PostgreSQL)

Dokumen ini **sumber kebenaran** lengkeng. Baca utuh sebelum menulis kode.
Pola mengikuti salak (di atas kit pomace); tiket v0: lengkeng#1, keputusan
payung rumman#12.

---

## 1. Apa yang dibangun

Lengkeng = kamar master Rumman versi lite untuk rumah minimum ERP Tumbuh
(sanca fondasi/IAM + lengkeng master + salak stok). Satu sumber kebenaran
internal untuk:

produk, varian, **SKU internal** (lowercase slug di varian, immutable),
kategori, unit of measure, dan lokasi — status `draft/active/archived`.

- **SKU adalah join key antar service.** Salak menyimpan stok per SKU ini;
  lengkeng tidak pernah menyimpan stok.
- Ditulis di Rust di atas kit pomace (`boot()`, health, telemetry, auth
  sanca aud=`lengkeng`) — wiring non-DB datang dari pomace, bukan ditulis ulang.

### Batas (non-scope v0 — jangan ditambah tanpa tiket)

- **Tidak ada stok** — milik salak (qty per SKU per lokasi).
- **Tidak ada harga beli/COGS/jurnal** — milik lime.
- **Tidak ada konten/gallery/SEO produk** — milik granate (content room),
  yang menunjuk produk lewat SKU.
- **Tidak ada mapping marketplace/pricing/sync** — fase berikutnya.
- Tidak ada order, pembayaran, atau inventory valuation di sini.

## 2. Invariant

1. **SKU immutable.** Hidup di `product_variants.sku` (unique, regex
   `^[a-z0-9]+(-[a-z0-9]+)*$`, sama persis salak). Tidak ada route/field
   update yang mengubahnya, dan trigger DB `LK001` menolak UPDATE sku.
2. **Fail-closed config.** `DATABASE_URL` kosong = mati di boot. `IAM_URL`/
   `IAM_JWKS_URL` setengah terisi = error di boot.
3. **SQL tangan via macro sqlx** (`query!`/`query_as!`), cache `.sqlx/`
   di-commit. Tidak ada ORM.
4. **Migrasi hanya lewat `sqlx migrate`** (`make migrate` / `lengkeng migrate`).
5. **Dependency satu arah:** `api → domain → db`. `db/` tidak boleh import
   `api`/`domain`. Tanpa `mod.rs` (`api.rs` + `api/`, dst).

## 3. Struktur

```
Cargo.toml                  pomace (git rev pin 67503dc — registry enforcement per app; pin sebelumnya ddc1cde membawa modul events) + axum 0.8 + sqlx 0.9 + async-nats + askama/axum-extra/rand/reqwest (console #4)
compose.yaml                postgres 18 dev (5439) + nats dev (4225)
Makefile                    db, nats, dev, migrate, prepare, test, clippy
migrations/                 0001 master lite + trigger SKU, 0002 event_outbox
src/
├── main.rs / cli.rs        serve | migrate
├── config.rs               fail-fast (DATABASE_URL wajib; IAM_* pasangan; NATS_URL opsional)
├── state.rs                AppState { cfg, pool, auth? }
├── startup.rs              build_app() + run() (worker outbox opsional)
├── api.rs / api/catalog.rs registry pomace `for_app("lengkeng", …)` + route mutasi (gate JWT+scope) & baca publik; error {"detail": ...}
├── console.rs              console server-rendered #4: login proxy sanca, cookie sesi, session_gate, CSRF, pesan error manusiawi
├── console/catalog.rs      halaman produk (list/form/detail/varian/arsip) + referensi kategori/UoM/lokasi; mutasi via domain yang sama
├── console/views.rs        struct template askama (render manual ke Html, tanpa askama_axum)
├── templates/              layout + login + error + products/{list,form,detail} + reference (CSS kecil inline, form biasa + redirect PRG)
├── domain/catalog.rs       use-case; mutasi produk/varian = data + outbox SATU tx
├── db/catalog.rs           query_as! kategori/UoM/lokasi/produk/varian
├── db/outbox.rs            enqueue/poll/mark_published
└── events.rs               topik + envelope pomace + worker NATS
tests/                      config, boot_smoke, db_catalog (sqlx::test), api_catalog (sqlx::test), registry (sqlx::test), console (sqlx::test: dev + IAM cookie)
.github/workflows/ci.yml    fmt + clippy -D warnings + test (postgres service, SQLX_OFFLINE)
```

Resep fitur baru: migrasi → `db/` → `domain/` → `api/` → `make prepare` →
`make fmt clippy test`.

## 4. API

| Route | Method | Gate | Catatan |
|---|---|---|---|
| `/categories`, `/units-of-measure`, `/locations` | POST, GET list | POST butuh token + scope `lengkeng.master.write` bila IAM diset | slug/code unique; duplikat = 409 |
| `/products` | POST, GET list | POST butuh token + scope | `{name, slug, category_id?, status?}` |
| `/products/{id}` | GET (dengan `variants`), PATCH | PATCH butuh token + scope | PATCH hanya name/slug/category/status; **tidak ada field sku** |
| `/products/{id}/variants` | POST (201), GET list | POST butuh token + scope | `{sku, option_values?, base_unit_id?, status?}`; sku duplikat = 409 |
| `/variants/by-sku/{sku}` | GET | publik (terdaftar di registry) | varian + `product` ringkas `{id, slug, name}`; sku tak valid = 400, tak ada = 404 |

### Console admin (`/console`, tiket #4)

Halaman server-rendered ala sanca (askama render manual ke `Html`, form
HTML biasa + redirect PRG, jalan tanpa JavaScript): `/console` → daftar
produk (search/filter/paging Fase A yang sama), tambah produk, detail
produk (tambah varian — SKU dibuat sekali — dan arsipkan), serta halaman
referensi kategori/UoM/lokasi (list + tambah). Error domain me-render
ulang form dengan pesan Bahasa Indonesia yang manusiawi dan nilai input
yang dipertahankan (SKU duplikat/slug invalid tampil jelas, bukan JSON).

Login mengikuti pola sanca sejauh masuk akal untuk service terpisah —
lengkeng bukan IAM, jadi tidak ada password/key sendiri:

- Form email/password ditukar ke sanca `POST {IAM_URL}/api/auth/login`
  dengan `app_slug` dari `IAM_APP_SLUG` (token beraud `lengkeng`, jalur
  yang didokumentasikan seed app lengkeng di sanca). Password hanya
  diteruskan, tidak disimpan/dilog; refresh token dibuang (logout lokal).
- Access token disimpan di cookie httpOnly `lengkeng_access`;
  `session_gate` menyuntikkan header `Authorization` sintetis, lalu
  `jwt_middleware` + registry yang sama dengan API memverifikasi.
  Tanpa cookie/token kedaluwarsa → 303 ke `/console/login?next=…`;
  permission kurang → halaman 403 HTML.
- Semua form POST console wajib CSRF double-submit cookie
  (`lengkeng_csrf`, pola sanca). Route console terdaftar di registry yang
  sama: halaman baca/login publik di registry (tetapi di balik
  `jwt_middleware` saat IAM diset), mutasi butuh `lengkeng.master.write`.
- Tanpa `IAM_*` (dev) console terbuka seperti API; halaman login
  menjelaskan mode dev.

Semua route API terdaftar di pomace `Registry::for_app("lengkeng", …)`
(`src/api.rs`): route baca publik, route mutasi wajib permission
`lengkeng.master.write` di klaim `scope` token sanca (dan `aud` harus
memuat `lengkeng`). Route yang tidak terdaftar ditolak 500 (fail-closed);
permission kurang / aud app lain = 403; tanpa token = 401. Gate role
lama `MUTATING_ROLES` tetap berlaku di `jwt_middleware` (lapis luar).

Semua list endpoint (`GET /categories|units-of-measure|locations|products`)
mendukung query **`q`** (substring case-insensitive atas name + slug/code),
**`status`** dan **`category_id`** (khusus products; status tak dikenal =
400), serta pagination terbatas **`limit`/`offset`** (default limit 50,
maks keras 200, offset default 0; di luar rentang = 400 — tidak ada list
unbounded). Urutan deterministik (`name`/`code`, lalu `id`) supaya paging
stabil. Respons list tetap array polos seperti v0.

Error bentuk `{"detail": "..."}`. Status tidak dikenal = 400. Produk tak
ada = 404. Tanpa `IAM_*` (dev) registry/JWT tidak dipasang dan route
mutasi terbuka — di prod wajib diset.

## 5. Konfigurasi env

| Env | Wajib | Default | Isi |
|---|---|---|---|
| `DATABASE_URL` | ✅ | — | `postgres://lengkeng:lengkeng@localhost:5439/lengkeng_dev` |
| `LENGKENG_BIND` | — | `127.0.0.1:4006` | alamat listen |
| `IAM_URL` + `IAM_JWKS_URL` | pasangan | — | keduanya terisi → auth JWT RS256 dipasang pada route mutasi |
| `IAM_JWT_AUDIENCE` | — | — | app slug sanca; daftarkan app `lengkeng` di sanca |
| `IAM_APP_SLUG` | — | `lengkeng` | slug app |
| `MUTATING_ROLES` | — | `admin,superadmin` | role boleh mutasi (gate JWT); ditambah wajib scope `lengkeng.master.write` di token (gate registry); `["*"]` = semua role |
| `NATS_URL` | — | — | diset = outbox worker menyala; tidak diset = mati + warning, event tertahan di outbox |

`LOG_FORMAT`/`RUST_LOG`/`REDACTION_*` dibaca pomace `boot()` (redaksi strict default).

## 6. Kontrak event

Envelope v0 pomace (`{event_id, occurred_at, producer, data}`, producer =
`lengkeng`), topik domain `catalog`:

- `rumman.catalog.product.created` — data `{product_id, slug, name, status, category_id}`; `event_id` = id produk.
- `rumman.catalog.product.updated` — PATCH non-archived; `event_id` baru (uuid v7).
- `rumman.catalog.product.archived` — PATCH dengan status `archived`.
- `rumman.catalog.variant.created` — data `{variant_id, product_id, sku, status, option_values, base_unit_id}`; `event_id` = id varian.

Mekanisme: transactional outbox pola salak — baris `event_outbox` ditulis
di tx yang sama dengan mutasi, worker poll 1 detik → publish NATS dengan
header `Nats-Msg-Id: <event_id>` → tandai `published_at`. At-least-once;
konsumen wajib idempotent per `event_id`. Rollback mutasi = tidak ada event.

## 7. Dev

```bash
make db        # postgres 18 di 5439
make nats      # nats dev di 4225 (opsional)
make migrate   # sqlx migrate run
make dev       # cargo watch
make test      # butuh DATABASE_URL (Makefile meng-export dari DB_URL)
make prepare   # refresh .sqlx setelah query/migrasi baru (wajib commit)
```

Test integrasi `#[sqlx::test]` terhadap Postgres nyata (db sementara per
test). `SQLX_OFFLINE=true cargo build` hijau dari cache `.sqlx/`.

Diperiksa: 2026-12-29 — tiket #4 (console admin server-rendered: login
proxy sanca + cookie sesi → gate pomace yang sama, halaman produk/varian/
arsip + referensi, error form manusiawi, CSRF); tiket #3
(search/filter/pagination list + `GET /variants/by-sku/{sku}`), tiket #2
(pomace 67503dc, registry enforcement, permission mutasi
`lengkeng.master.write`); v0 tiket #1.
