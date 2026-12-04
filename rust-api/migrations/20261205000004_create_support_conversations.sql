-- Order support: a customer opens a conversation about one of their orders, it waits in the
-- staff queue, and exactly one operator accepts it.

CREATE TABLE support_conversations (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    order_id    BIGINT      NOT NULL REFERENCES orders (id) ON DELETE CASCADE,
    customer_id BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The operator who accepted it (NULL while waiting, or if that account is deleted)
    operator_id BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    status      TEXT        NOT NULL DEFAULT 'waiting' CHECK (status IN ('waiting', 'active', 'closed')),
    -- The customer's opening message, shown in the operator queue
    subject     TEXT        NOT NULL CHECK (char_length(subject) BETWEEN 1 AND 500),
    closed_by   BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    accepted_at TIMESTAMPTZ,
    closed_at   TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (status <> 'waiting' OR (operator_id IS NULL AND accepted_at IS NULL)),
    CHECK (status <> 'active' OR accepted_at IS NOT NULL),
    CHECK (status <> 'closed' OR closed_at IS NOT NULL)
);

-- At most one open conversation per order: a double click or two tabs cannot open two.
-- The application relies on this index (ON CONFLICT) rather than check-then-insert.
CREATE UNIQUE INDEX support_conversations_open_order_key ON support_conversations (order_id) WHERE status <> 'closed';
-- Staff queue: waiting first-come first-served
CREATE INDEX support_conversations_queue_idx ON support_conversations (status, created_at, id);
CREATE INDEX support_conversations_customer_idx ON support_conversations (customer_id, created_at DESC, id DESC);
CREATE INDEX support_conversations_operator_idx ON support_conversations (operator_id, status) WHERE operator_id IS NOT NULL;
CREATE INDEX support_conversations_closed_by_idx ON support_conversations (closed_by) WHERE closed_by IS NOT NULL;

CREATE TABLE support_messages (
    id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    conversation_id BIGINT      NOT NULL REFERENCES support_conversations (id) ON DELETE CASCADE,
    -- NULL once the sender's account is deleted; the text stays for the record
    sender_id       BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    body            TEXT        NOT NULL CHECK (char_length(body) BETWEEN 1 AND 2000),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX support_messages_conversation_idx ON support_messages (conversation_id, id);
CREATE INDEX support_messages_sender_idx ON support_messages (sender_id) WHERE sender_id IS NOT NULL;
