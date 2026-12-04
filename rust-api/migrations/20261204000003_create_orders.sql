-- Orders. Line items snapshot name and price, so later catalog edits never rewrite history.
CREATE TABLE orders (
    id                   BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id              BIGINT      NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    status               TEXT        NOT NULL DEFAULT 'pending'
                         CHECK (status IN ('pending', 'paid', 'shipped', 'delivered', 'cancelled')),
    total_cents          BIGINT      NOT NULL CHECK (total_cents >= 0),
    shipping_name        TEXT        NOT NULL,
    shipping_address     TEXT        NOT NULL,
    shipping_city        TEXT        NOT NULL,
    shipping_postal_code TEXT        NOT NULL,
    notes                TEXT,
    created_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at           TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX orders_user_idx ON orders (user_id, created_at DESC, id DESC);
CREATE INDEX orders_status_idx ON orders (status, created_at DESC, id DESC);
CREATE INDEX orders_newest_idx ON orders (created_at DESC, id DESC);

CREATE TABLE order_items (
    id               BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    order_id         BIGINT  NOT NULL REFERENCES orders (id) ON DELETE CASCADE,
    -- NULL once the product is deleted; the snapshot below keeps the line readable
    product_id       BIGINT  REFERENCES products (id) ON DELETE SET NULL,
    product_name     TEXT    NOT NULL,
    unit_price_cents BIGINT  NOT NULL CHECK (unit_price_cents >= 0),
    quantity         INTEGER NOT NULL CHECK (quantity > 0)
);

CREATE INDEX order_items_order_idx ON order_items (order_id);
CREATE INDEX order_items_product_idx ON order_items (product_id);
