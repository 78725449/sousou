-- ============================================================================
-- 0032: 运维视图统一口径 — 渠道/来源/分类快照/用户封禁
-- ============================================================================

-- 申请来源渠道（Bot 用户名）与审核时快照（TGCred/质量/分类等）
ALTER TABLE submission_reviews
    ADD COLUMN IF NOT EXISTS source_bot_username TEXT NOT NULL DEFAULT '';

ALTER TABLE submission_reviews
    ADD COLUMN IF NOT EXISTS snapshot JSONB NOT NULL DEFAULT '{}'::jsonb;

CREATE INDEX IF NOT EXISTS idx_submission_reviews_submitted_by
    ON submission_reviews (submitted_by);

CREATE INDEX IF NOT EXISTS idx_submission_reviews_bot
    ON submission_reviews (source_bot_username);

-- 用户封禁（后台用户列表操作；仅记录状态，后续接入鉴权/搜索拦截）
CREATE TABLE IF NOT EXISTS user_bans (
    tg_user_id BIGINT PRIMARY KEY,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    reason TEXT NOT NULL DEFAULT '',
    banned_by TEXT NOT NULL DEFAULT '',
    banned_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);