-- 0001_master.sql (tiket #1)
-- Lengkeng = kamar master Rumman (lite): kategori, UoM, lokasi, produk,
-- varian. SKU hidup di variant, lowercase slug immutable (join key antar
-- service — salak menyimpan stok per SKU ini). Bukan stok, bukan jurnal,
-- bukan konten, bukan mapping marketplace (non-scope tiket #1).

CREATE TABLE categories (
    id         UUID PRIMARY KEY DEFAULT uuidv7(),
    slug       TEXT NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    name       TEXT NOT NULL CHECK (btrim(name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE units_of_measure (
    id         UUID PRIMARY KEY DEFAULT uuidv7(),
    code       TEXT NOT NULL UNIQUE CHECK (btrim(code) <> '' AND code = btrim(code)),
    name       TEXT NOT NULL CHECK (btrim(name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE locations (
    id         UUID PRIMARY KEY DEFAULT uuidv7(),
    code       TEXT NOT NULL UNIQUE CHECK (btrim(code) <> '' AND code = btrim(code)),
    name       TEXT NOT NULL CHECK (btrim(name) <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE products (
    id          UUID PRIMARY KEY DEFAULT uuidv7(),
    name        TEXT NOT NULL CHECK (btrim(name) <> ''),
    slug        TEXT NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    category_id UUID REFERENCES categories(id) ON DELETE RESTRICT,
    status      TEXT NOT NULL DEFAULT 'draft'
                CHECK (status IN ('draft', 'active', 'archived')),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE product_variants (
    id            UUID PRIMARY KEY DEFAULT uuidv7(),
    product_id    UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    -- SKU: identity varian. Unique global, immutable (trigger di bawah).
    sku           TEXT NOT NULL UNIQUE CHECK (sku ~ '^[a-z0-9]+(-[a-z0-9]+)*$'),
    -- Opsi bebas per varian, mis. {"ukuran":"L","warna":"merah"}.
    option_values JSONB NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(option_values) = 'object'),
    base_unit_id  UUID REFERENCES units_of_measure(id) ON DELETE RESTRICT,
    status        TEXT NOT NULL DEFAULT 'draft'
                  CHECK (status IN ('draft', 'active', 'archived')),
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_product_variants_product_id ON product_variants (product_id);

-- SKU immutable di level DB juga: UPDATE yang mengubah sku ditolak,
-- bukan cuma tidak ada route-nya. SQLSTATE 'LK001'.
CREATE OR REPLACE FUNCTION reject_variant_sku_change() RETURNS trigger AS $$
BEGIN
    IF NEW.sku IS DISTINCT FROM OLD.sku THEN
        RAISE EXCEPTION 'sku is immutable' USING ERRCODE = 'LK001';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_product_variants_sku_immutable
    BEFORE UPDATE ON product_variants
    FOR EACH ROW EXECUTE FUNCTION reject_variant_sku_change();
