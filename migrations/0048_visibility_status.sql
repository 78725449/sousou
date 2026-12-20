-- ============================================================================
-- 0048: 全局可见性状态收敛 —— 已索引 / 已隐藏
--   - tg_peers.status      : active|pending|dead|blacklisted -> indexed|hidden
--   - indexed_documents.status : 新增（indexed|hidden）
--   - admission_reviews.flow_status : 去掉 down（下架归状态，不归审核）
--   - tg_users : 用户昵称/@username 展示缓存（唯一身份仍是 tg_user_id）
-- ============================================================================

-- 1) tg_peers 状态值域收敛
ALTER TABLE tg_peers DROP CONSTRAINT IF EXISTS tg_peers_status_check;
UPDATE tg_peers SET status = 'indexed' WHERE status = 'active';
UPDATE tg_peers SET status = 'hidden'  WHERE status IN ('pending', 'dead', 'blacklisted');
ALTER TABLE tg_peers ALTER COLUMN status SET DEFAULT 'indexed';
ALTER TABLE tg_peers
    ADD CONSTRAINT tg_peers_status_check CHECK (status IN ('indexed', 'hidden'));

-- 2) 内容（文档）可见性状态
ALTER TABLE indexed_documents
    ADD COLUMN IF NOT EXISTS status TEXT NOT NULL DEFAULT 'indexed';
ALTER TABLE indexed_documents DROP CONSTRAINT IF EXISTS indexed_documents_status_check;
ALTER TABLE indexed_documents
    ADD CONSTRAINT indexed_documents_status_check CHECK (status IN ('indexed', 'hidden'));
CREATE INDEX IF NOT EXISTS idx_docs_status ON indexed_documents (status);

-- 软门禁隐藏原因（空串 = 通过门禁）：low_value_noise / lure_ad / promotion / cross_posted_ad
ALTER TABLE indexed_documents
    ADD COLUMN IF NOT EXISTS gate_reason TEXT NOT NULL DEFAULT '';

-- 3) 收录审核只保留审核流程状态（已通过的行退出工作台，下架属于可见性状态）
UPDATE admission_reviews SET flow_status = 'human_rejected' WHERE flow_status = 'down';
ALTER TABLE admission_reviews DROP CONSTRAINT IF EXISTS admission_reviews_flow_status_check;
ALTER TABLE admission_reviews
    ADD CONSTRAINT admission_reviews_flow_status_check
    CHECK (flow_status IN ('pending_review', 'pending_rating', 'approved', 'rejected', 'human_rejected'));

-- 4) 用户昵称/@username 展示缓存（非身份、非外键；身份唯一是 tg_user_id）
CREATE TABLE IF NOT EXISTS tg_users (
    tg_user_id BIGINT PRIMARY KEY,
    username TEXT NOT NULL DEFAULT '',
    nickname TEXT NOT NULL DEFAULT '',
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
