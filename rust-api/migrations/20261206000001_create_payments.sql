-- Online payments through a pluggable payment service provider (Stripe today, `fake` in
-- development). The provider is a column, not a CHECK list, so adding one needs no migration.
--
-- Invariants the database itself enforces (the application never has to be trusted with them):
--   * an order has at most one live or successful payment: no double charge, ever;
--   * a provider's payment id maps to one local payment;
--   * amounts are positive integers in the currency's minor unit, refunds never exceed them;
--   * timestamps match statuses (a succeeded payment has `succeeded_at`, ...).
--
-- Lock order everywhere (checkout, payments, cancellations): orders -> payments -> products.

-- The account's Stripe Customer (`cus_...`): created on its first payment and reused after, so
-- payments, receipts and disputes of one person are grouped in the Stripe dashboard
ALTER TABLE users
    ADD COLUMN stripe_customer_id TEXT
        CONSTRAINT users_stripe_customer_id_format CHECK (stripe_customer_id ~ '^cus_[A-Za-z0-9]{1,250}$');
CREATE UNIQUE INDEX users_stripe_customer_id_key ON users (stripe_customer_id) WHERE stripe_customer_id IS NOT NULL;

-- Checkout idempotency in the database: the Redis key is the fast path, this one holds even when
-- Redis is down. A retried checkout with the same Idempotency-Key returns the first order.
ALTER TABLE orders
    ADD COLUMN idempotency_key TEXT
        CONSTRAINT orders_idempotency_key_format CHECK (idempotency_key ~ '^[A-Za-z0-9_-]{8,64}$');
CREATE UNIQUE INDEX orders_user_idempotency_key ON orders (user_id, idempotency_key) WHERE idempotency_key IS NOT NULL;

CREATE TABLE payments (
    id                    BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    order_id              BIGINT      NOT NULL REFERENCES orders (id) ON DELETE RESTRICT,
    user_id               BIGINT      NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    provider              TEXT        NOT NULL CHECK (provider ~ '^[a-z][a-z0-9_]{1,31}$'),
    -- The provider's object (Stripe PaymentIntent `pi_...`). NULL only until the provider has
    -- answered the create call; the call is retried with `idempotency_key`, never duplicated.
    provider_payment_id   TEXT        CHECK (char_length(provider_payment_id) BETWEEN 1 AND 255),
    provider_customer_id  TEXT        CHECK (char_length(provider_customer_id) BETWEEN 1 AND 255),
    status                TEXT        NOT NULL DEFAULT 'pending'
                          CHECK (status IN ('pending', 'requires_action', 'processing', 'succeeded', 'failed', 'cancelled', 'refunded')),
    -- Snapshot of the order's total in the checkout currency: what the customer is charged
    amount_minor          BIGINT      NOT NULL CHECK (amount_minor > 0),
    currency              CHAR(3)     NOT NULL REFERENCES currencies (code) ON DELETE RESTRICT,
    currency_minor_unit   SMALLINT    NOT NULL CHECK (currency_minor_unit BETWEEN 0 AND 4),
    amount_refunded_minor BIGINT      NOT NULL DEFAULT 0 CHECK (amount_refunded_minor >= 0),
    -- Sent with every provider write (`<key>:create`, `<key>:cancel`, `<key>:refund`): a retry
    -- after a timeout, a crash or a race between replicas never charges or refunds twice
    idempotency_key       TEXT        NOT NULL CHECK (idempotency_key ~ '^[A-Za-z0-9_-]{16,100}$'),
    -- The payment succeeded but cannot pay its order (cancelled meanwhile, already paid, amount
    -- mismatch): the reconciler refunds it until the provider confirms
    refund_due            BOOLEAN     NOT NULL DEFAULT FALSE,
    failure_code          TEXT        CHECK (char_length(failure_code) <= 100),
    failure_message       TEXT        CHECK (char_length(failure_message) <= 1000),
    -- Last time the provider's state was read (webhook, customer, reconciler)
    last_synced_at        TIMESTAMPTZ,
    succeeded_at          TIMESTAMPTZ,
    failed_at             TIMESTAMPTZ,
    cancelled_at          TIMESTAMPTZ,
    refunded_at           TIMESTAMPTZ,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT payments_refund_within_amount CHECK (amount_refunded_minor <= amount_minor),
    CONSTRAINT payments_refund_due_needs_success CHECK (NOT refund_due OR status = 'succeeded'),
    CONSTRAINT payments_succeeded_at CHECK (status NOT IN ('succeeded', 'refunded') OR succeeded_at IS NOT NULL),
    CONSTRAINT payments_failed_at CHECK ((status = 'failed') = (failed_at IS NOT NULL)),
    CONSTRAINT payments_cancelled_at CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL)),
    CONSTRAINT payments_refunded_at CHECK ((status = 'refunded') = (refunded_at IS NOT NULL)),
    -- Leaving `pending` means the provider answered, so it gave its id (local `failed` excepted:
    -- the provider refused to create anything)
    CONSTRAINT payments_provider_id_present CHECK (status IN ('pending', 'failed') OR provider_payment_id IS NOT NULL)
);

CREATE UNIQUE INDEX payments_idempotency_key ON payments (idempotency_key);
CREATE UNIQUE INDEX payments_provider_payment_key ON payments (provider, provider_payment_id) WHERE provider_payment_id IS NOT NULL;
-- At most one live or successful payment per order: the database refuses a double charge even
-- if every lock above it were bypassed
CREATE UNIQUE INDEX payments_one_live_per_order ON payments (order_id)
    WHERE status IN ('pending', 'requires_action', 'processing', 'succeeded');
CREATE INDEX payments_order_idx ON payments (order_id, id DESC);
CREATE INDEX payments_user_idx ON payments (user_id, created_at DESC);
CREATE INDEX payments_newest_idx ON payments (created_at DESC, id DESC);
CREATE INDEX payments_status_idx ON payments (status, created_at DESC, id DESC);
-- The reconciler's queues: open payments by staleness, and refunds still owed
CREATE INDEX payments_open_sync_idx ON payments (COALESCE(last_synced_at, created_at))
    WHERE status IN ('pending', 'requires_action', 'processing');
CREATE INDEX payments_refund_due_idx ON payments (updated_at) WHERE refund_due;

-- Every webhook the provider delivered, verified, for audits and support ("did Stripe tell us?").
-- Unique per provider event: a redelivery is recognised. Pruned after 90 days.
CREATE TABLE payment_events (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    provider    TEXT        NOT NULL CHECK (provider ~ '^[a-z][a-z0-9_]{1,31}$'),
    event_id    TEXT        NOT NULL CHECK (char_length(event_id) BETWEEN 1 AND 255),
    event_type  TEXT        NOT NULL CHECK (char_length(event_type) BETWEEN 1 AND 100),
    -- NULL: an event about something this shop did not create (another integration on the account)
    payment_id  BIGINT      REFERENCES payments (id) ON DELETE SET NULL,
    livemode    BOOLEAN     NOT NULL,
    payload     JSONB       NOT NULL,
    deliveries  INTEGER     NOT NULL DEFAULT 1 CHECK (deliveries > 0),
    received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_received_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX payment_events_provider_event_key ON payment_events (provider, event_id);
CREATE INDEX payment_events_payment_idx ON payment_events (payment_id, received_at DESC) WHERE payment_id IS NOT NULL;
CREATE INDEX payment_events_received_idx ON payment_events (received_at);
