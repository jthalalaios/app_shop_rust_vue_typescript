-- Catalog: categories and products. Money is integer cents (never floating point).
CREATE TABLE categories (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name       TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    slug       TEXT        NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX categories_slug_key ON categories (slug);

CREATE TABLE products (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    category_id BIGINT      NOT NULL REFERENCES categories (id) ON DELETE RESTRICT,
    name        TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    -- Cosmetic (pretty URLs); products are addressed by id
    slug        TEXT        NOT NULL,
    description TEXT        NOT NULL DEFAULT '' CHECK (char_length(description) <= 5000),
    price_cents BIGINT      NOT NULL CHECK (price_cents >= 0),
    -- CHECK is the last line of defence against overselling
    stock       INTEGER     NOT NULL CHECK (stock >= 0),
    image_url   TEXT,
    is_active   BOOLEAN     NOT NULL DEFAULT TRUE,
    created_by  BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Storefront listings only ever show active products: partial indexes per sort order
CREATE INDEX products_active_newest_idx ON products (created_at DESC, id DESC) WHERE is_active;
CREATE INDEX products_active_category_idx ON products (category_id, created_at DESC, id DESC) WHERE is_active;
CREATE INDEX products_active_price_idx ON products (price_cents, id) WHERE is_active;
CREATE INDEX products_active_name_idx ON products (name, id) WHERE is_active;
-- Back office lists everything, newest first
CREATE INDEX products_all_idx ON products (id DESC);
CREATE INDEX products_category_idx ON products (category_id);
-- Search: ILIKE '%term%' on the name
CREATE INDEX products_name_trgm_idx ON products USING gin (name gin_trgm_ops);
