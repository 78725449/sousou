-- ============================================================================
-- 0011: keyword targeting (R-20/R-21) — keywords + keyword_targets.
-- ============================================================================

CREATE TABLE IF NOT EXISTS keywords (
    id BIGSERIAL PRIMARY KEY,
    title TEXT NOT NULL UNIQUE,
    money_cents BIGINT NOT NULL DEFAULT 0,
    sea BIGINT NOT NULL DEFAULT 0,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS keyword_targets (
    id BIGSERIAL PRIMARY KEY,
    keyword_id BIGINT NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    peer_id BIGINT NOT NULL,
    sort INT NOT NULL DEFAULT 0,
    paid_until TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (keyword_id, peer_id)
);

CREATE INDEX IF NOT EXISTS idx_keyword_targets_kw ON keyword_targets (keyword_id, sort DESC);
