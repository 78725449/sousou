-- ============================================================================
-- 0008: generalize index schema (R-14) — additive, dual-write compatible.
-- ============================================================================

-- Generic entity keys / attributes so new verticals do not need new columns.
ALTER TABLE indexed_documents
    ADD COLUMN IF NOT EXISTS entity_keys TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN IF NOT EXISTS attrs JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN IF NOT EXISTS profile_version TEXT NOT NULL DEFAULT 'video@1';

-- Backfill entity_keys from the legacy media_codes column.
UPDATE indexed_documents
SET entity_keys = media_codes
WHERE entity_keys = '{}'::text[] AND media_codes <> '{}'::text[];

CREATE INDEX IF NOT EXISTS idx_docs_entity_keys ON indexed_documents USING GIN (entity_keys);

-- Peer directory: categories / tags / bot peers.
ALTER TABLE tg_peers
    ADD COLUMN IF NOT EXISTS category_id BIGINT,
    ADD COLUMN IF NOT EXISTS tags TEXT[] NOT NULL DEFAULT '{}';

ALTER TABLE tg_peers DROP CONSTRAINT IF EXISTS tg_peers_peer_type_check;
ALTER TABLE tg_peers
    ADD CONSTRAINT tg_peers_peer_type_check
    CHECK (peer_type IN ('channel', 'group', 'forum', 'bot'));