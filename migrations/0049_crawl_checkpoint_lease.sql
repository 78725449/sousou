-- ============================================================================
-- 0049: 采集任务租约与检查点 —— 主 worker 也走统一租约接口
--   - crawl_submissions.stage : shallow | full（重排/全量阶段持久化）
--   - crawl_checkpoints       : newest_cursor（刷新）+ oldest_cursor（补历史）
-- ============================================================================

ALTER TABLE crawl_submissions
    ADD COLUMN IF NOT EXISTS stage TEXT NOT NULL DEFAULT 'shallow';

CREATE INDEX IF NOT EXISTS idx_crawl_submissions_lease
    ON crawl_submissions (state, lease_until);

CREATE TABLE IF NOT EXISTS crawl_checkpoints (
    subject_key TEXT PRIMARY KEY,
    newest_cursor BIGINT NOT NULL DEFAULT 0,
    oldest_cursor BIGINT NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
