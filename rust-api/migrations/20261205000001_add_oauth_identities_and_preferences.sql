-- Social sign-in (Google OAuth 2.0 / OpenID Connect) and per-user preferences.

-- Accounts created through Google have no local password until the user sets one. NULL (not an
-- empty string or a fake hash) makes "has a password" explicit and can never verify.
ALTER TABLE users ALTER COLUMN password_hash DROP NOT NULL;

-- UI language follows the user across devices (display currency: next migration)
ALTER TABLE users
    ADD COLUMN locale     TEXT NOT NULL DEFAULT 'en' CHECK (locale IN ('en', 'el')),
    ADD COLUMN avatar_url TEXT CHECK (avatar_url IS NULL OR (avatar_url LIKE 'https://%' AND char_length(avatar_url) <= 2048));

-- One row per (provider account -> local user) link. `provider_user_id` is the OIDC `sub`
-- claim: stable for the life of the Google account, unlike the email address.
CREATE TABLE user_identities (
    id               BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id          BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    provider         TEXT        NOT NULL CHECK (provider IN ('google')),
    provider_user_id TEXT        NOT NULL CHECK (char_length(provider_user_id) BETWEEN 1 AND 255),
    -- Email as the provider reported it at link time (informational; never used to log in)
    email            TEXT        CHECK (email IS NULL OR char_length(email) <= 254),
    last_used_at     TIMESTAMPTZ,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A provider account maps to exactly one local user...
CREATE UNIQUE INDEX user_identities_provider_subject_key ON user_identities (provider, provider_user_id);
-- ...and a local user links at most one account per provider
CREATE UNIQUE INDEX user_identities_user_provider_key ON user_identities (user_id, provider);
