-- Multi-currency. Prices are stored once, in the base currency (EUR), as integer cents.
-- Other currencies are display and checkout currencies: an order snapshots the rate it was
-- placed at, so later rate updates never rewrite what a customer was charged.

CREATE TABLE currencies (
    code            CHAR(3)       PRIMARY KEY CHECK (code ~ '^[A-Z]{3}$'),
    name            TEXT          NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    symbol          TEXT          NOT NULL CHECK (char_length(symbol) BETWEEN 1 AND 8),
    -- ISO 4217 minor unit: 2 for EUR (cents), 0 for JPY
    minor_unit      SMALLINT      NOT NULL CHECK (minor_unit BETWEEN 0 AND 4),
    -- Units of this currency per 1 unit of the base currency. NULL until the first successful
    -- fetch: a currency without a real rate is never offered (no made-up seed rates).
    -- NUMERIC, never floating point: conversions are exact decimal arithmetic in Postgres.
    rate            NUMERIC(24, 10) CHECK (rate IS NULL OR rate > 0),
    is_base         BOOLEAN       NOT NULL DEFAULT FALSE,
    is_active       BOOLEAN       NOT NULL DEFAULT TRUE,
    rate_updated_at TIMESTAMPTZ,
    created_at      TIMESTAMPTZ   NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ   NOT NULL DEFAULT now(),
    -- The base currency converts to itself at exactly 1 and can never be switched off
    CONSTRAINT currencies_base_is_identity CHECK (NOT is_base OR (rate = 1 AND is_active))
);

-- Exactly one base currency at most (the seed below provides it)
CREATE UNIQUE INDEX currencies_single_base_key ON currencies (is_base) WHERE is_base;

-- Append-only history of every rate applied: audits and "what rate did order X use" answers
CREATE TABLE exchange_rates (
    id                  BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    base_code           CHAR(3)         NOT NULL REFERENCES currencies (code) ON DELETE RESTRICT,
    quote_code          CHAR(3)         NOT NULL REFERENCES currencies (code) ON DELETE CASCADE,
    rate                NUMERIC(24, 10) NOT NULL CHECK (rate > 0),
    source              TEXT            NOT NULL CHECK (char_length(source) BETWEEN 1 AND 50),
    -- When the provider says the rate was published (may lag the fetch)
    provider_updated_at TIMESTAMPTZ,
    fetched_at          TIMESTAMPTZ     NOT NULL DEFAULT now(),
    CHECK (base_code <> quote_code)
);

CREATE INDEX exchange_rates_quote_idx ON exchange_rates (quote_code, fetched_at DESC);

INSERT INTO currencies (code, name, symbol, minor_unit, rate, is_base, rate_updated_at) VALUES
    ('EUR', 'Euro', '€', 2, 1, TRUE, now());

INSERT INTO currencies (code, name, symbol, minor_unit) VALUES
    ('USD', 'US Dollar', '$', 2),
    ('GBP', 'Pound Sterling', '£', 2),
    ('CHF', 'Swiss Franc', 'CHF', 2),
    ('JPY', 'Japanese Yen', '¥', 0),
    ('CAD', 'Canadian Dollar', 'CA$', 2),
    ('AUD', 'Australian Dollar', 'A$', 2),
    ('SEK', 'Swedish Krona', 'kr', 2),
    ('NOK', 'Norwegian Krone', 'kr', 2),
    ('DKK', 'Danish Krone', 'kr', 2),
    ('PLN', 'Polish Złoty', 'zł', 2),
    ('CZK', 'Czech Koruna', 'Kč', 2),
    ('HUF', 'Hungarian Forint', 'Ft', 2),
    ('RON', 'Romanian Leu', 'lei', 2),
    ('TRY', 'Turkish Lira', '₺', 2);

-- Display currency preference; falls back to the base currency if that currency is removed
ALTER TABLE users
    ADD COLUMN currency CHAR(3) NOT NULL DEFAULT 'EUR' REFERENCES currencies (code) ON DELETE SET DEFAULT;

-- Orders: the currency the customer chose and the exact rate used. `total_cents` stays the
-- base-currency (EUR) amount, which is what revenue reports sum up.
ALTER TABLE orders
    ADD COLUMN currency             CHAR(3)         NOT NULL DEFAULT 'EUR' REFERENCES currencies (code) ON DELETE RESTRICT,
    ADD COLUMN exchange_rate        NUMERIC(24, 10) NOT NULL DEFAULT 1 CHECK (exchange_rate > 0),
    -- Snapshotted too: amounts must render the same even if the currency row changes later
    ADD COLUMN currency_minor_unit  SMALLINT        NOT NULL DEFAULT 2 CHECK (currency_minor_unit BETWEEN 0 AND 4),
    ADD COLUMN currency_total_minor BIGINT;

UPDATE orders SET currency_total_minor = total_cents;
ALTER TABLE orders
    ALTER COLUMN currency_total_minor SET NOT NULL,
    ADD CONSTRAINT orders_currency_total_minor_check CHECK (currency_total_minor >= 0);
CREATE INDEX orders_currency_idx ON orders (currency);

ALTER TABLE order_items ADD COLUMN currency_unit_price_minor BIGINT;
UPDATE order_items SET currency_unit_price_minor = unit_price_cents;
ALTER TABLE order_items
    ALTER COLUMN currency_unit_price_minor SET NOT NULL,
    ADD CONSTRAINT order_items_currency_unit_price_minor_check CHECK (currency_unit_price_minor >= 0);

-- Optimistic locking for the back office: every write bumps `version`, and an edit made from
-- a stale form (stock sold in the meantime) is refused instead of silently overwriting it.
ALTER TABLE products ADD COLUMN version INTEGER NOT NULL DEFAULT 1 CHECK (version > 0);
