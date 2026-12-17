-- ============================================================================
-- 0030: 采集管理编排 — 渠道配置 + 统一采集任务队列
-- ============================================================================

CREATE TABLE IF NOT EXISTS collection_sources (
    id BIGSERIAL PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('search_group', 'third_party_bot')),
    mode TEXT NOT NULL DEFAULT 'listen',
    target TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    priority INT NOT NULL DEFAULT 10,
    rate_limit_per_min INT NOT NULL DEFAULT 6,
    max_pages INT NOT NULL DEFAULT 20,
    reply_timeout_secs INT NOT NULL DEFAULT 15,
    parser_version TEXT NOT NULL DEFAULT 'v1',
    bound_account TEXT,
    note TEXT NOT NULL DEFAULT '',
    last_cursor TEXT,
    last_activity_at TIMESTAMPTZ,
    last_error TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS collection_tasks (
    id BIGSERIAL PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('keyword_collect', 'link_collect', 'submission_collect')),
    source_id BIGINT REFERENCES collection_sources(id) ON DELETE SET NULL,
    target TEXT NOT NULL,
    trigger_kind TEXT NOT NULL DEFAULT 'manual',
    priority INT NOT NULL DEFAULT 10,
    state TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'processing', 'done', 'failed')),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    result_count INT NOT NULL DEFAULT 0,
    attempts INT NOT NULL DEFAULT 0,
    lease_owner TEXT,
    lease_until TIMESTAMPTZ,
    error TEXT NOT NULL DEFAULT '',
    parent_task_id BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    finished_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_collection_tasks_claim
    ON collection_tasks (state, priority DESC, id ASC);
CREATE INDEX IF NOT EXISTS idx_collection_tasks_kind_state
    ON collection_tasks (kind, state);
CREATE INDEX IF NOT EXISTS idx_collection_tasks_source
    ON collection_tasks (source_id, created_at DESC);