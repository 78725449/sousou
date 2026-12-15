-- ============================================================================
-- 0016: federation snapshots + collector nodes + crawl task lease (P3).
-- ============================================================================

CREATE TABLE IF NOT EXISTS keyword_snapshots (
    id BIGSERIAL PRIMARY KEY,
    keyword TEXT NOT NULL,
    engine TEXT NOT NULL DEFAULT 'aggregate',
    fetched_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_keyword_snapshots_kw ON keyword_snapshots (lower(keyword), id DESC);

CREATE TABLE IF NOT EXISTS federated_items (
    id BIGSERIAL PRIMARY KEY,
    snapshot_id BIGINT NOT NULL REFERENCES keyword_snapshots(id) ON DELETE CASCADE,
    position INT NOT NULL,
    username TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    member_count INT NOT NULL DEFAULT 0,
    kind TEXT NOT NULL DEFAULT 'channel',
    state TEXT NOT NULL DEFAULT 'federated',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (snapshot_id, position)
);

CREATE TABLE IF NOT EXISTS collector_nodes (
    node_id TEXT PRIMARY KEY,
    capabilities TEXT[] NOT NULL DEFAULT '{}',
    last_heartbeat TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

ALTER TABLE crawl_submissions
    ADD COLUMN IF NOT EXISTS lease_until TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS owner_node TEXT,
    ADD COLUMN IF NOT EXISTS attempts INT NOT NULL DEFAULT 0;
