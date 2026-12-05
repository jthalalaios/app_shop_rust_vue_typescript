-- State of the exchange rate job: one row, shared by every API replica and kept across
-- restarts, so the schedule and the retry ladder (1 min, 1 h, 2 h, 1 day) survive deploys.
--
-- The row is also the job's lock. A replica claims a due run with
--   UPDATE ... SET next_attempt_at = now() + lease WHERE next_attempt_at <= now()
-- and only one of several concurrent replicas gets the row back. If that replica dies
-- mid-run, the lease runs out and another replica takes over.
CREATE TABLE exchange_rate_sync (
    id                   BOOLEAN     PRIMARY KEY DEFAULT TRUE CHECK (id),
    next_attempt_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Failed runs since the last success: picks the next step of the retry ladder
    consecutive_failures INTEGER     NOT NULL DEFAULT 0 CHECK (consecutive_failures >= 0),
    last_attempt_at      TIMESTAMPTZ,
    last_success_at      TIMESTAMPTZ,
    last_error           TEXT        CHECK (last_error IS NULL OR char_length(last_error) <= 500),
    updated_at           TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Due at once: a fresh install (or an upgrade) fetches rates as soon as the API starts
INSERT INTO exchange_rate_sync DEFAULT VALUES;
