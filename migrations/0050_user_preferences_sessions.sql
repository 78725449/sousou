-- ============================================================================
-- 0050: 用户显式偏好与会话游标（画像推断仍读 traffic_events / search_tasks，不建第二事件流）
-- ============================================================================

CREATE TABLE IF NOT EXISTS user_preferences (
    tg_user_id BIGINT PRIMARY KEY,
    city TEXT NOT NULL DEFAULT '',
    domains TEXT[] NOT NULL DEFAULT '{}',
    content_types TEXT[] NOT NULL DEFAULT '{}',
    languages TEXT[] NOT NULL DEFAULT '{}',
    digest_subscribed BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS user_sessions (
    tg_user_id BIGINT NOT NULL,
    surface TEXT NOT NULL,
    round INTEGER NOT NULL DEFAULT 0,
    seen_keys TEXT[] NOT NULL DEFAULT '{}',
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (tg_user_id, surface)
);