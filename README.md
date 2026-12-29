# lengkeng

Kamar master Rumman versi lite (ERP Tumbuh): satu sumber kebenaran internal
untuk produk, varian, SKU (lowercase slug, immutable), kategori, unit of
measure, dan lokasi. Dibangun di Rust di atas kit
[pomace](https://github.com/wandyirawan/pomace), mengikuti pola salak.

Bukan stok (salak), bukan jurnal/COGS (lime), bukan konten (granate),
bukan mapping marketplace (fase berikutnya). Kontrak lengkap: [AGENTS.md](AGENTS.md).

## Jalan lokal

```bash
make db        # postgres 18 dev di port 5439
make migrate   # terapkan migrasi
make dev       # server di 127.0.0.1:4006 (tanpa IAM_* = dev terbuka)
make test
```

Contoh:

```bash
curl -s localhost:4006/products -H 'content-type: application/json' -d '{
  "name": "Kaos Polos", "slug": "kaos-polos", "status": "active"}'
# varian (SKU dibuat sekali, tidak pernah bisa diubah):
curl -s localhost:4006/products/<id>/variants -H 'content-type: application/json' -d '{
  "sku": "kaos-polos-merah-l", "option_values": {"warna": "merah"}}'
curl -s localhost:4006/products/<id>   # produk + variants
```

Dengan `NATS_URL` diset, event `rumman.catalog.product.*` /
`rumman.catalog.variant.created` terbit dari transactional outbox;
tanpa NATS, event tertahan aman di tabel `event_outbox`.

Console admin server-rendered tersedia di `http://127.0.0.1:4006/console`
(tambah produk + varian/SKU, kelola kategori/UoM/lokasi, arsip produk —
tanpa curl/SQL). Dengan `IAM_*` terisi, login lewat sanca (`aud=lengkeng`,
mutasi butuh scope `lengkeng.master.write`); tanpa IAM console terbuka
(mode dev). Detail kontrak: [AGENTS.md](AGENTS.md) §4 "Console admin".

Lisensi: Apache-2.0 (lihat [LICENSE](LICENSE)).
