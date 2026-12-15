-- ============================================================================
-- 0017: menu orchestration + ranking definitions/snapshots (P3 编排层).
-- The bot / web / mini-app read menus and ranking snapshots instead of code.
-- ============================================================================

CREATE TABLE IF NOT EXISTS menu_items (
    id BIGSERIAL PRIMARY KEY,
    slot INT NOT NULL DEFAULT 0,
    sort INT NOT NULL DEFAULT 0,
    label TEXT NOT NULL,
    icon TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    visibility TEXT NOT NULL DEFAULT 'all',
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS ranking_defs (
    key TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    metric TEXT NOT NULL,
    filter JSONB NOT NULL DEFAULT '{}'::jsonb,
    limit_n INT NOT NULL DEFAULT 20,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS ranking_snapshots (
    rank_key TEXT PRIMARY KEY REFERENCES ranking_defs(key) ON DELETE CASCADE,
    computed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    items JSONB NOT NULL DEFAULT '[]'::jsonb
);

INSERT INTO menu_items (slot, sort, label, icon, kind, payload) VALUES
    (0, 10, '热搜', '🔥', 'hot_keywords', '{}'::jsonb),
    (0, 20, '发现', '🧭', 'category_list', '{}'::jsonb),
    (1, 10, '群频道榜', '🏆', 'ranking_index', '{}'::jsonb),
    (1, 20, '我的', '👤', 'action', '{"action":"me"}'::jsonb),
    (2, 10, '帮助', '🤝', 'page', '{"page":"help"}'::jsonb),
    (2, 20, '赚钱', '🎁', 'action', '{"action":"earn"}'::jsonb),
    (3, 10, '添加到群组', '➕', 'action', '{"action":"add_to_group"}'::jsonb),
    (3, 20, '添加到频道', '➕', 'action', '{"action":"add_to_channel"}'::jsonb);

INSERT INTO ranking_defs (key, title, metric, filter, limit_n) VALUES
    ('most_active_group', '最活跃群', 'most_active', '{"branch":"group"}'::jsonb, 20),
    ('hot_updating_channel', '热更频道', 'hot_updating', '{"branch":"channel"}'::jsonb, 20),
    ('new_quality', '新晋优质', 'new_quality', '{}'::jsonb, 20)
ON CONFLICT (key) DO NOTHING;
