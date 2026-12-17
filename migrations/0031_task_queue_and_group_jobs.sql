-- ============================================================================
-- 0031: 任务管理 — 用户搜索任务台账、事件、通用出站任务与群事件去重
-- ============================================================================

-- 群内搜索门禁配置（加载到现有 group_settings，不另建平级表）
ALTER TABLE group_settings
    ADD COLUMN IF NOT EXISTS search_enabled BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN IF NOT EXISTS search_max_units INT NOT NULL DEFAULT 20,
    ADD COLUMN IF NOT EXISTS search_rate_per_user_min INT NOT NULL DEFAULT 30,
    ADD COLUMN IF NOT EXISTS search_rate_per_chat_min INT NOT NULL DEFAULT 20,
    ADD COLUMN IF NOT EXISTS admin_exempt BOOLEAN NOT NULL DEFAULT TRUE;

-- 采集任务可反查来源用户搜索任务
ALTER TABLE collection_tasks
    ADD COLUMN IF NOT EXISTS search_task_id BIGINT;
CREATE INDEX IF NOT EXISTS idx_collection_tasks_search_task
    ON collection_tasks (search_task_id) WHERE search_task_id IS NOT NULL;

-- 用户搜索任务台账：每次新搜索一条；翻页/筛选只更新同一条并追加事件
CREATE TABLE IF NOT EXISTS search_tasks (
    id BIGSERIAL PRIMARY KEY,
    query_token TEXT NOT NULL DEFAULT '',
    source_kind TEXT NOT NULL DEFAULT 'bot_private'
        CHECK (source_kind IN ('bot_private', 'bot_group', 'miniapp')),
    bot_id BIGINT NOT NULL DEFAULT 0,
    bot_username TEXT NOT NULL DEFAULT '',
    chat_id BIGINT NOT NULL DEFAULT 0,
    chat_title TEXT NOT NULL DEFAULT '',
    source_group_id BIGINT,
    tg_user_id BIGINT,
    user_name TEXT NOT NULL DEFAULT '',
    keyword TEXT NOT NULL,
    filters JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL DEFAULT 'running'
        CHECK (status IN ('running', 'done', 'failed')),
    aggregation_state TEXT NOT NULL DEFAULT 'not_needed'
        CHECK (aggregation_state IN ('not_needed', 'disabled', 'queued', 'running', 'done', 'failed')),
    result_count INT NOT NULL DEFAULT 0,
    latency_ms BIGINT NOT NULL DEFAULT 0,
    message_id INT,
    collection_task_id BIGINT,
    revision BIGINT NOT NULL DEFAULT 0,
    interaction_count BIGINT NOT NULL DEFAULT 0,
    last_interaction_at TIMESTAMPTZ,
    error TEXT NOT NULL DEFAULT '',
    expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    finished_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_search_tasks_created
    ON search_tasks (created_at DESC);
CREATE INDEX IF NOT EXISTS idx_search_tasks_token
    ON search_tasks (query_token, id DESC);
CREATE INDEX IF NOT EXISTS idx_search_tasks_user
    ON search_tasks (tg_user_id, chat_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_search_tasks_chat
    ON search_tasks (chat_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_search_tasks_status
    ON search_tasks (status, created_at DESC);

-- 搜索交互事件：Bot 翻页/筛选回调、MiniApp 打开结果等（蓝字外链点击不可观测）
CREATE TABLE IF NOT EXISTS search_task_events (
    id BIGSERIAL PRIMARY KEY,
    task_id BIGINT NOT NULL REFERENCES search_tasks(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_search_task_events_task
    ON search_task_events (task_id, id);

-- 通用出站任务：搜索消息延迟删除、后续欢迎清理/验证提醒/定时消息共用
CREATE TABLE IF NOT EXISTS bot_jobs (
    id BIGSERIAL PRIMARY KEY,
    bot_username TEXT NOT NULL DEFAULT '',
    chat_id BIGINT NOT NULL DEFAULT 0,
    job_kind TEXT NOT NULL,
    dedupe_key TEXT UNIQUE,
    search_task_id BIGINT,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    run_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    state TEXT NOT NULL DEFAULT 'queued'
        CHECK (state IN ('queued', 'processing', 'done', 'failed')),
    attempts INT NOT NULL DEFAULT 0,
    lease_owner TEXT,
    lease_until TIMESTAMPTZ,
    last_error TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    finished_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS idx_bot_jobs_claim
    ON bot_jobs (bot_username, state, run_at, id);

-- Telegram 更新/消息事件去重（按机器人 + 群 + 事件键）
CREATE TABLE IF NOT EXISTS group_events (
    id BIGSERIAL PRIMARY KEY,
    bot_username TEXT NOT NULL DEFAULT '',
    chat_id BIGINT NOT NULL,
    event_key TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (bot_username, chat_id, event_key)
);
