-- Global chat room and its moderation.

CREATE TABLE chat_messages (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id    BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    body       TEXT        NOT NULL CHECK (char_length(body) BETWEEN 1 AND 500),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- History pages walk the primary key backwards; this one serves ON DELETE CASCADE from users
CREATE INDEX chat_messages_user_idx ON chat_messages (user_id);

-- Active mutes: at most one per user. Unmuting deletes the row; expiry is checked on read,
-- so nothing has to run when a timed mute ends.
CREATE TABLE chat_mutes (
    user_id    BIGINT      PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    muted_by   BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    reason     TEXT        CHECK (reason IS NULL OR char_length(reason) <= 200),
    -- NULL = until a moderator unmutes
    expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (expires_at IS NULL OR expires_at > created_at)
);

CREATE INDEX chat_mutes_muted_by_idx ON chat_mutes (muted_by);

-- Append-only audit trail of every moderation action
CREATE TABLE chat_moderation_log (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    actor_id   BIGINT      REFERENCES users (id) ON DELETE SET NULL,
    target_id  BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    action     TEXT        NOT NULL CHECK (action IN ('mute', 'unmute')),
    reason     TEXT        CHECK (reason IS NULL OR char_length(reason) <= 200),
    expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX chat_moderation_log_target_idx ON chat_moderation_log (target_id, created_at DESC);
CREATE INDEX chat_moderation_log_actor_idx ON chat_moderation_log (actor_id);
