-- Email verification for password registrations, and a transactional outbox for email.

-- NULL until the owner proves the address. Everyone who exists before this migration (seeded,
-- Google and earlier registrations) is grandfathered in as verified.
ALTER TABLE users ADD COLUMN email_verified_at TIMESTAMPTZ;
UPDATE users SET email_verified_at = created_at;
-- Pruning abandoned, never-verified registrations scans only those
CREATE INDEX users_unverified_created_idx ON users (created_at) WHERE email_verified_at IS NULL;

-- One live verification link per user (a new link replaces the previous one). Only the
-- SHA-256 of the token is stored: a database leak does not leak working links. `email` pins
-- the link to the address it was sent to.
CREATE TABLE email_verification_tokens (
    user_id    BIGINT      PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    email      TEXT        NOT NULL,
    token_hash BYTEA       NOT NULL CHECK (octet_length(token_hash) = 32),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX email_verification_tokens_hash_key ON email_verification_tokens (token_hash);
CREATE INDEX email_verification_tokens_expires_idx ON email_verification_tokens (expires_at);

-- Transactional outbox: an email is written in the same transaction as the change that
-- causes it (no "account created but the email was lost" and no "email for a rolled back
-- account"), then delivered by a background worker with retries. Workers on every replica
-- claim rows with FOR UPDATE SKIP LOCKED and a lease (`next_attempt_at`), so each email is
-- handled by one worker at a time and a crashed worker's emails are picked up again.
CREATE TABLE outbound_emails (
    id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind            TEXT        NOT NULL CHECK (char_length(kind) BETWEEN 1 AND 50),
    -- Deleting the user drops its undelivered email
    user_id         BIGINT      REFERENCES users (id) ON DELETE CASCADE,
    to_email        TEXT        NOT NULL CHECK (char_length(to_email) BETWEEN 3 AND 254),
    to_name         TEXT        CHECK (to_name IS NULL OR char_length(to_name) <= 100),
    subject         TEXT        NOT NULL CHECK (char_length(subject) BETWEEN 1 AND 255),
    -- Bodies can hold secrets (verification links): cleared once delivered or given up
    body_html       TEXT,
    body_text       TEXT,
    attempts        INTEGER     NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    sent_at         TIMESTAMPTZ,
    failed_at       TIMESTAMPTZ,
    last_error      TEXT        CHECK (last_error IS NULL OR char_length(last_error) <= 1000),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (sent_at IS NULL OR failed_at IS NULL),
    -- Pending email has its bodies; finished email has none
    CHECK ((sent_at IS NULL AND failed_at IS NULL) = (body_html IS NOT NULL AND body_text IS NOT NULL))
);

-- The worker's queue: pending rows by due time
CREATE INDEX outbound_emails_due_idx ON outbound_emails (next_attempt_at) WHERE sent_at IS NULL AND failed_at IS NULL;
CREATE INDEX outbound_emails_user_idx ON outbound_emails (user_id) WHERE user_id IS NOT NULL;
CREATE INDEX outbound_emails_created_idx ON outbound_emails (created_at);
