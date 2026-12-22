-- 0053: cross-node publish lock for lexical split/catalog publication (B07).
-- The local Tantivy writer mutex is the in-process fast path; this lease serializes
-- publication across nodes and lets a stale owner be taken over after TTL expiry.
CREATE TABLE IF NOT EXISTS index_publish_locks (
    lock_key TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    fence BIGINT NOT NULL DEFAULT 1,
    acquired_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_index_publish_locks_expires
    ON index_publish_locks (expires_at);