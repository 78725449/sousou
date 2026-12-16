-- ============================================================================
-- 0022: 收录管理 — 用户收录申请、审核队列、机器人管理员状态。
-- 算法权重继续复用 app_settings（key = ranking_weights），不新增重复配置表。
-- ============================================================================

ALTER TABLE group_settings
    ADD COLUMN IF NOT EXISTS bot_is_admin BOOLEAN NOT NULL DEFAULT FALSE;

CREATE TABLE IF NOT EXISTS submission_reviews (
    id BIGSERIAL PRIMARY KEY,
    chat_id BIGINT NOT NULL,
    chat_username TEXT,
    chat_title TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL DEFAULT 'channel' CHECK (kind IN ('channel', 'group')),
    submitted_by BIGINT NOT NULL DEFAULT 0,
    member_count INT NOT NULL DEFAULT 0,
    bot_admin BOOLEAN NOT NULL DEFAULT FALSE,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected')),
    review_note TEXT NOT NULL DEFAULT '',
    corrected_kind TEXT,
    corrected_score DOUBLE PRECISION,
    algorithm_score DOUBLE PRECISION NOT NULL DEFAULT 0,
    reviewed_by BIGINT,
    reviewed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (chat_id)
);

CREATE INDEX IF NOT EXISTS idx_submission_reviews_status_created
    ON submission_reviews (status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_submission_reviews_kind_status
    ON submission_reviews (kind, status, created_at DESC);
