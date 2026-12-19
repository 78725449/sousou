-- ============================================================================
-- 0043: 关键词排名广告（首个 SOSO 标准层样版）
-- 原则：
--   - 复用 ad_slots / ad_orders 作为唯一产品目录与订单状态机，不新建平行广告表；
--   - 名次库存 = 关键词 × 名次(1-10)，同一名次同时只允许一个已支付占用；
--   - 定价公式尚未验证：ad_slots.rank_prices_cents 允许后台配置 10 档月价，
--     留空则回退 price_cents，不在代码里猜公式；
--   - quote_expires_at 记录 24h 锁价展示时间；过期后的自动处理规则待确认，不设默认任务；
--   - ad_inventory_reminders 是通用广告库存提醒订阅表（按 inventory_key 复用）。
-- ============================================================================

ALTER TABLE ad_slots ADD COLUMN IF NOT EXISTS rank_prices_cents JSONB NOT NULL DEFAULT '[]'::jsonb;

-- 关键词排名在 SOSO 前台为月租；只调整仍是初始种子的行，不覆盖后台已自定义配置。
UPDATE ad_slots
SET duration_days = 30, updated_at = NOW()
WHERE slot_key = 'keyword_rank'
  AND kind = 'keyword_rank'
  AND price_cents = 1000
  AND duration_days = 7
  AND capacity = 20
  AND target_chat = ''
  AND revenue_share_bps = 0;

ALTER TABLE ad_orders ADD COLUMN IF NOT EXISTS rank_position SMALLINT;
ALTER TABLE ad_orders ADD COLUMN IF NOT EXISTS quote_expires_at TIMESTAMPTZ;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'ad_orders_rank_position_check'
    ) THEN
        ALTER TABLE ad_orders ADD CONSTRAINT ad_orders_rank_position_check
            CHECK (rank_position IS NULL OR (rank_position BETWEEN 1 AND 10));
    END IF;
END $$;

CREATE TABLE IF NOT EXISTS ad_inventory_reminders (
    owner_tg_uid BIGINT NOT NULL,
    inventory_key TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (owner_tg_uid, inventory_key)
);
CREATE INDEX IF NOT EXISTS idx_ad_inventory_reminders_key
    ON ad_inventory_reminders (inventory_key);
