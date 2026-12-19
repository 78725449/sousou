-- ============================================================================
-- 0044: 关键词流量事实与关键词排名报价基础
-- 原则：
--   - search_logs 保留原始 query_raw，同时增加 query_norm / search_task_id；
--     同一首屏搜索任务只允许一条搜索事实（聚合等待后重跑不重复计数）；
--   - ad_events 统一记录搜索广告曝光/点击事实，不强制外键绑定存量 ad_campaigns；
--   - ad_orders.quote_snapshot 保存报价时的特征快照与计算依据；
--   - 关键词排名不再生成 ad_campaigns 竞价影子，历史影子停用。
-- ============================================================================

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

CREATE TABLE IF NOT EXISTS ad_events (
    id BIGSERIAL PRIMARY KEY,
    event_type TEXT NOT NULL CHECK (event_type IN ('impression', 'click')),
    order_id BIGINT,
    campaign_id BIGINT,
    slot_id BIGINT,
    keyword_norm TEXT NOT NULL DEFAULT '',
    query_norm TEXT NOT NULL DEFAULT '',
    placement TEXT NOT NULL DEFAULT '',
    rank_position SMALLINT,
    surface TEXT NOT NULL DEFAULT '',
    tg_user_id BIGINT,
    bot_username TEXT NOT NULL DEFAULT '',
    source_group_id BIGINT,
    search_task_id BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_ad_events_keyword_created
    ON ad_events (keyword_norm, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_ad_events_order_type
    ON ad_events (order_id, event_type);
CREATE INDEX IF NOT EXISTS idx_ad_events_slot_created
    ON ad_events (slot_id, created_at DESC);
CREATE UNIQUE INDEX IF NOT EXISTS uq_ad_events_impression_task
    ON ad_events (search_task_id, order_id, rank_position)
    WHERE event_type = 'impression'
      AND search_task_id IS NOT NULL
      AND order_id IS NOT NULL;

ALTER TABLE ad_orders
    ADD COLUMN IF NOT EXISTS quote_snapshot JSONB NOT NULL DEFAULT '{}'::jsonb;

CREATE INDEX IF NOT EXISTS idx_ad_orders_keyword_rank_live
    ON ad_orders (kind, lower(keyword), rank_position, status, ends_at);

-- keyword_rank 由固定名次库存直接投放，不允许再进入通用竞价影子。
UPDATE ad_campaigns
SET is_active = FALSE
WHERE order_id IN (SELECT id FROM ad_orders WHERE kind = 'keyword_rank');
