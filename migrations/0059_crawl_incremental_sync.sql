-- ============================================================================
-- 0059: RI-03 incremental sync (bounded gap backfill + change buffer)
--   - crawl_checkpoints.pending_gaps : JSONB array of {low, high}
--   - crawl_sync_changes             : buffered source edits/deletes, replay after publish
-- ============================================================================

ALTER TABLE crawl_checkpoints
    ADD COLUMN IF NOT EXISTS pending_gaps JSONB NOT NULL DEFAULT '[]'::jsonb;

CREATE TABLE IF NOT EXISTS crawl_sync_changes (
    id BIGSERIAL PRIMARY KEY,
    subject_key TEXT NOT NULL,
    doc_id TEXT NOT NULL,
    message_id BIGINT,
    kind TEXT NOT NULL CHECK (kind IN ('delete', 'edit')),
    payload JSONB,
    dedupe_key TEXT NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    applied_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_crawl_sync_changes_pending
    ON crawl_sync_changes (subject_key, applied_at, id);

CREATE INDEX IF NOT EXISTS idx_crawl_sync_changes_deletions
    ON crawl_sync_changes (subject_key, kind, id);