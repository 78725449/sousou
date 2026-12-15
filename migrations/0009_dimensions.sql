-- ============================================================================
-- 0009: data-driven dimensions (R-15) — categories / facets / quick_filters.
-- New verticals add rows, not schema.
-- ============================================================================

CREATE TABLE IF NOT EXISTS categories (
    id BIGSERIAL PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    parent_id BIGINT REFERENCES categories(id) ON DELETE SET NULL,
    vertical TEXT NOT NULL DEFAULT 'generic',
    sort INT NOT NULL DEFAULT 0,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS facets (
    id BIGSERIAL PRIMARY KEY,
    vertical TEXT NOT NULL,
    key TEXT NOT NULL,
    code TEXT NOT NULL,
    label TEXT NOT NULL,
    sort INT NOT NULL DEFAULT 0,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (vertical, key, code)
);

CREATE TABLE IF NOT EXISTS quick_filters (
    id BIGSERIAL PRIMARY KEY,
    vertical TEXT NOT NULL,
    facet_key TEXT NOT NULL DEFAULT 'video',
    code TEXT NOT NULL,
    label TEXT NOT NULL,
    sort INT NOT NULL DEFAULT 0,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (vertical, facet_key, code)
);

-- Seed the protected video baseline (matches the bot's pre-R-16 hard-coded tabs).
INSERT INTO categories (slug, name, vertical, sort) VALUES
    ('video', '视频', 'video', 10),
    ('channel', '频道', 'generic', 20),
    ('group', '群组', 'generic', 30)
ON CONFLICT (slug) DO NOTHING;

INSERT INTO facets (vertical, key, code, label, sort) VALUES
    ('video', 'video', 'all',  '全部', 0),
    ('video', 'video', 'long', '长片 >15分钟', 10),
    ('video', 'video', 'hd',   '高清', 20),
    ('video', 'video', 'sub',  '中字', 30)
ON CONFLICT (vertical, key, code) DO NOTHING;

INSERT INTO quick_filters (vertical, facet_key, code, label, sort) VALUES
    ('video', 'video', 'long', '长片 >15分钟', 10),
    ('video', 'video', 'hd',   '高清', 20),
    ('video', 'video', 'sub',  '中字', 30)
ON CONFLICT (vertical, facet_key, code) DO NOTHING;