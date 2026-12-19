-- ============================================================================
-- 0045: 唯一流量主干 —— traffic_tokens / traffic_events + 搜索入口统一
-- 原则：
--   - 不为广告/互推/群验证/搜索结果各建一套 token 或事件表；
--   - ad_events 与 search_task_events 回填后收敛进 traffic_events；
--   - search_tasks.source_kind 迁移为统一 entry_kind；
--   - 幂等补列以兼容已应用旧版 0044 的数据库。
-- ============================================================================

-- 0) 幂等修复：旧版 0044 可能已落库但缺少后补的 query_norm。
ALTER TABLE search_logs ADD COLUMN IF NOT EXISTS query_norm TEXT NOT NULL DEFAULT '';
ALTER TABLE search_logs ADD COLUMN IF NOT EXISTS search_task_id BIGINT;
UPDATE search_logs
SET query_norm = lower(regexp_replace(btrim(query_raw), '[[:space:]]+', ' ', 'g'))
WHERE query_norm = '';
CREATE UNIQUE INDEX IF NOT EXISTS uq_search_logs_task
    ON search_logs (search_task_id)
    WHERE search_task_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_search_logs_query_norm_created
    ON search_logs (query_norm, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_search_logs_query_norm_user
    ON search_logs (query_norm, tg_user_id, created_at DESC);

-- 1) 统一流量 token 表（/start 深链、/r 跳转、MiniApp open、验证挑战、邀请共用）
CREATE TABLE IF NOT EXISTS traffic_tokens (
    token TEXT PRIMARY KEY,
    purpose TEXT NOT NULL,
    creator_tg_uid BIGINT NOT NULL DEFAULT 0,
    bot_id BIGINT NOT NULL DEFAULT 0,
    bot_username TEXT NOT NULL DEFAULT '',
    entry_kind TEXT NOT NULL DEFAULT '',
    search_task_id BIGINT,
    order_id BIGINT,
    campaign_id BIGINT,
    source_chat_id BIGINT,
    target_kind TEXT NOT NULL DEFAULT '',
    target_ref TEXT NOT NULL DEFAULT '',
    target_url TEXT NOT NULL DEFAULT '',
    meta JSONB NOT NULL DEFAULT '{}'::jsonb,
    expires_at TIMESTAMPTZ,
    single_use BOOLEAN NOT NULL DEFAULT FALSE,
    used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_traffic_tokens_purpose
    ON traffic_tokens (purpose, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_traffic_tokens_task
    ON traffic_tokens (search_task_id)
    WHERE search_task_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_traffic_tokens_target
    ON traffic_tokens (purpose, target_ref);
CREATE INDEX IF NOT EXISTS idx_traffic_tokens_expiry
    ON traffic_tokens (expires_at)
    WHERE expires_at IS NOT NULL;

-- 2) 唯一漏斗事件主干
CREATE TABLE IF NOT EXISTS traffic_events (
    id BIGSERIAL PRIMARY KEY,
    event_type TEXT NOT NULL,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    received_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    tg_user_id BIGINT,
    identity_source TEXT NOT NULL DEFAULT '',
    traffic_token TEXT,
    search_task_id BIGINT,
    order_id BIGINT,
    campaign_id BIGINT,
    entry_kind TEXT NOT NULL DEFAULT '',
    surface TEXT NOT NULL DEFAULT '',
    bot_username TEXT NOT NULL DEFAULT '',
    source_chat_id BIGINT,
    source_group_id BIGINT,
    target_kind TEXT NOT NULL DEFAULT '',
    target_ref TEXT NOT NULL DEFAULT '',
    target_url TEXT NOT NULL DEFAULT '',
    placement TEXT NOT NULL DEFAULT '',
    rank_position SMALLINT,
    query_norm TEXT NOT NULL DEFAULT '',
    matched_keyword_norm TEXT NOT NULL DEFAULT '',
    attribution_level TEXT NOT NULL DEFAULT 'unknown',
    meta JSONB NOT NULL DEFAULT '{}'::jsonb,
    dedupe_key TEXT
);
CREATE INDEX IF NOT EXISTS idx_traffic_events_type_time
    ON traffic_events (event_type, occurred_at DESC);
CREATE INDEX IF NOT EXISTS idx_traffic_events_task
    ON traffic_events (search_task_id, event_type)
    WHERE search_task_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_traffic_events_order
    ON traffic_events (order_id, event_type)
    WHERE order_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_traffic_events_user_time
    ON traffic_events (tg_user_id, occurred_at DESC)
    WHERE tg_user_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_traffic_events_token
    ON traffic_events (traffic_token)
    WHERE traffic_token IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_traffic_events_target
    ON traffic_events (target_kind, target_ref);
CREATE INDEX IF NOT EXISTS idx_traffic_events_ad_kw
    ON traffic_events (matched_keyword_norm, occurred_at DESC)
    WHERE placement <> '';
CREATE UNIQUE INDEX IF NOT EXISTS uq_traffic_events_dedupe
    ON traffic_events (dedupe_key)
    WHERE dedupe_key IS NOT NULL;

-- 3) 回填并移除旧的 ad_events（保留原语义，不伪造身份来源）
DO $$
BEGIN
    IF to_regclass('public.ad_events') IS NOT NULL THEN
        INSERT INTO traffic_events (
            event_type, occurred_at, received_at, tg_user_id, identity_source,
            traffic_token, search_task_id, order_id, campaign_id, entry_kind, surface,
            bot_username, source_chat_id, source_group_id, target_kind, target_ref,
            target_url, placement, rank_position, query_norm, matched_keyword_norm,
            attribution_level, meta, dedupe_key
        )
        SELECT
            COALESCE(event_type, 'impression'),
            COALESCE(created_at, NOW()),
            COALESCE(created_at, NOW()),
            tg_user_id,
            CASE WHEN tg_user_id IS NULL THEN 'unknown' ELSE 'legacy_ad_event' END,
            NULL,
            search_task_id,
            order_id,
            campaign_id,
            'legacy',
            COALESCE(surface, ''),
            COALESCE(bot_username, ''),
            source_group_id,
            source_group_id,
            '',
            '',
            '',
            COALESCE(placement, ''),
            rank_position,
            COALESCE(query_norm, ''),
            COALESCE(keyword_norm, ''),
            'unknown',
            jsonb_build_object('legacy_source', 'ad_events', 'slot_id', slot_id),
            'legacy:ad_events:' || id::text
        FROM ad_events
        ON CONFLICT DO NOTHING;
        DROP TABLE ad_events;
    END IF;
END $$;

-- 4) 回填并移除旧的 search_task_events（旧记录无点击者身份 → unknown，不猜）
DO $$
BEGIN
    IF to_regclass('public.search_task_events') IS NOT NULL THEN
        INSERT INTO traffic_events (
            event_type, occurred_at, received_at, identity_source, search_task_id,
            entry_kind, surface, attribution_level, meta, dedupe_key
        )
        SELECT
            'click',
            created_at,
            created_at,
            'legacy_task_event',
            task_id,
            'legacy',
            'legacy_task_event',
            'unknown',
            COALESCE(payload, '{}'::jsonb)
                || jsonb_build_object('legacy_kind', kind, 'legacy_source', 'search_task_events'),
            'legacy:search_task_events:' || id::text
        FROM search_task_events
        ON CONFLICT DO NOTHING;
        DROP TABLE search_task_events;
    END IF;
END $$;

-- 5) 搜索任务入口统一：source_kind → entry_kind，并记录发起令牌
ALTER TABLE search_tasks ADD COLUMN IF NOT EXISTS entry_kind TEXT NOT NULL DEFAULT 'bot_private';
ALTER TABLE search_tasks ADD COLUMN IF NOT EXISTS traffic_token TEXT;
DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM information_schema.columns
        WHERE table_schema = 'public'
          AND table_name = 'search_tasks'
          AND column_name = 'source_kind'
    ) THEN
        UPDATE search_tasks
        SET entry_kind = CASE source_kind
            WHEN 'bot_group' THEN 'own_search_group'
            WHEN 'bot_private' THEN 'bot_private'
            WHEN 'miniapp' THEN 'miniapp'
            ELSE COALESCE(NULLIF(source_kind, ''), 'bot_private')
        END;
        ALTER TABLE search_tasks DROP COLUMN source_kind;
    END IF;
END $$;
CREATE INDEX IF NOT EXISTS idx_search_tasks_entry_kind
    ON search_tasks (entry_kind, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_search_tasks_traffic_token
    ON search_tasks (traffic_token)
    WHERE traffic_token IS NOT NULL;
