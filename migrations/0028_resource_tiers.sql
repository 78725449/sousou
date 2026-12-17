-- ============================================================================
-- 0028: 资源生命周期档位（G/F/E/D）— 与审核状态 status 正交
--   G = 第三方关键词线索（未采集，可搜最低）
--   F = 已采集待认领（可搜低于 E/D）
--   E = 已收录·新秀扶持期（30 天）
--   D = 已收录·扶持期满（与 E 搜索同权）
-- 存量已收录资源默认为 D（不追溯进入新秀榜）。
-- ============================================================================

ALTER TABLE tg_peers
    ADD COLUMN IF NOT EXISTS tier TEXT NOT NULL DEFAULT 'D',
    ADD COLUMN IF NOT EXISTS tier_since TIMESTAMPTZ;

ALTER TABLE tg_peers DROP CONSTRAINT IF EXISTS tg_peers_tier_check;
ALTER TABLE tg_peers
    ADD CONSTRAINT tg_peers_tier_check CHECK (tier IN ('G', 'F', 'E', 'D'));

CREATE INDEX IF NOT EXISTS idx_tg_peers_tier_since ON tg_peers (tier, tier_since);