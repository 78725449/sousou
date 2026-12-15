-- ============================================================================
-- 0015: discovery links (P3) — link-only candidates from aggregate search,
--       submissions, snowball links and directory imports. Content harvesting is a
--       separate explicit switch (DISCOVERY_HARVEST_ENABLED, default OFF).
-- ============================================================================

CREATE TABLE IF NOT EXISTS discovery_links (
    id BIGSERIAL PRIMARY KEY,
    keyword TEXT NOT NULL,
    source TEXT NOT NULL,
    username TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    member_count INT NOT NULL DEFAULT 0,
    kind TEXT NOT NULL DEFAULT 'channel',
    harvest_state TEXT NOT NULL DEFAULT 'pending',
    discovered_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (keyword, source, username)
);

CREATE INDEX IF NOT EXISTS idx_discovery_links_state ON discovery_links (harvest_state, id);
