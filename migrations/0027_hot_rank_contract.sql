-- ============================================================================
-- 0027: hot rank contract — 热搜榜只保留自然热度 + 人工顺序 + 启停。
--
-- 删除旧的 pinned / hidden / weight 语义：
--   enabled = NOT hidden（保留停用状态）
--   sort    = 人工排序（10, 20, 30 ...；0 表示未编排，按自然热度）
-- ============================================================================

ALTER TABLE hot_keyword_meta ADD COLUMN IF NOT EXISTS enabled BOOLEAN NOT NULL DEFAULT TRUE;

DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM information_schema.columns
        WHERE table_name = 'hot_keyword_meta' AND column_name = 'hidden'
    ) THEN
        UPDATE hot_keyword_meta SET enabled = NOT hidden;
    END IF;
END $$;

ALTER TABLE hot_keyword_meta DROP COLUMN IF EXISTS pinned;
ALTER TABLE hot_keyword_meta DROP COLUMN IF EXISTS hidden;
ALTER TABLE hot_keyword_meta DROP COLUMN IF EXISTS weight;
