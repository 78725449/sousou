-- ============================================================================
-- 0021: 榜单管理 — 四个榜单定义 + 可手工创建/排序的榜单条目。
-- 默认顺序未来由算法写入 score（快照）；当前先支持人工条目与手动排序（sort）。
-- ============================================================================

CREATE TABLE IF NOT EXISTS ranking_entries (
    id BIGSERIAL PRIMARY KEY,
    def_key TEXT NOT NULL REFERENCES ranking_defs(key) ON DELETE CASCADE,
    target TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL DEFAULT 'channel',
    sort INT NOT NULL DEFAULT 0,
    pinned BOOLEAN NOT NULL DEFAULT FALSE,
    hidden BOOLEAN NOT NULL DEFAULT FALSE,
    score DOUBLE PRECISION NOT NULL DEFAULT 0,
    meta JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (def_key, target)
);

INSERT INTO ranking_defs (key, title, metric, filter, limit_n) VALUES
    ('newcomer', '新秀榜', 'manual', '{"branch":"newcomer"}'::jsonb, 20),
    ('group', '群组榜', 'manual', '{"branch":"group"}'::jsonb, 20),
    ('channel', '频道榜', 'manual', '{"branch":"channel"}'::jsonb, 20),
    ('video', '视频榜', 'manual', '{"branch":"video"}'::jsonb, 20)
ON CONFLICT (key) DO NOTHING;
