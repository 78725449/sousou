-- ============================================================================
-- 0041: 统一广告位目录 + 广告订单状态机（SOSO 6 类广告 / itboy 订单模型）
-- 原则：
--   - ad_slots 是唯一广告产品目录（价格/时长/容量/目标/分成）；
--   - ad_orders 是唯一购买与生命周期状态机（快照、幂等、审核、投放、到期、退款）；
--   - 搜索广告订单审核通过后由系统自动生成 ad_campaigns 投放影子（不手工重复创建）；
--   - 频道/群组广告变现通过统一收益引擎的 channel_revenue 分账。
-- ============================================================================

CREATE TABLE IF NOT EXISTS ad_slots (
    id BIGSERIAL PRIMARY KEY,
    slot_key TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN (
        'keyword_rank', 'brand_cert', 'search_top_carousel',
        'search_bottom_button', 'group_pinned_carousel', 'channel_ad'
    )),
    description TEXT NOT NULL DEFAULT '',
    price_cents BIGINT NOT NULL DEFAULT 0 CHECK (price_cents >= 0),
    duration_days INT NOT NULL DEFAULT 7 CHECK (duration_days BETWEEN 1 AND 365),
    capacity INT NOT NULL DEFAULT 1 CHECK (capacity BETWEEN 1 AND 50),
    target_chat TEXT NOT NULL DEFAULT '',
    revenue_share_bps INT NOT NULL DEFAULT 0 CHECK (revenue_share_bps BETWEEN 0 AND 10000),
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_ad_slots_kind_enabled ON ad_slots (kind, enabled);

CREATE TABLE IF NOT EXISTS ad_orders (
    id BIGSERIAL PRIMARY KEY,
    owner_tg_uid BIGINT NOT NULL,
    slot_id BIGINT NOT NULL REFERENCES ad_slots(id),
    request_key TEXT NOT NULL DEFAULT '',
    slot_name TEXT NOT NULL,
    kind TEXT NOT NULL,
    price_cents BIGINT NOT NULL CHECK (price_cents >= 0),
    duration_days INT NOT NULL CHECK (duration_days BETWEEN 1 AND 365),
    target_chat TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL,
    target_url TEXT NOT NULL,
    keyword TEXT NOT NULL DEFAULT '',
    content TEXT NOT NULL DEFAULT '',
    match_mode TEXT NOT NULL DEFAULT 'broad',
    is_nsfw BOOLEAN NOT NULL DEFAULT FALSE,
    revenue_share_bps INT NOT NULL DEFAULT 0 CHECK (revenue_share_bps BETWEEN 0 AND 10000),
    status TEXT NOT NULL DEFAULT 'pending_review' CHECK (status IN (
        'pending_review', 'dispatching', 'delivery_issue', 'active', 'completed', 'rejected', 'refunded'
    )),
    review_note TEXT NOT NULL DEFAULT '',
    reviewed_at TIMESTAMPTZ,
    starts_at TIMESTAMPTZ,
    ends_at TIMESTAMPTZ,
    delivered_at TIMESTAMPTZ,
    delivery_message_id BIGINT,
    delivery_error TEXT NOT NULL DEFAULT '',
    refunded_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE UNIQUE INDEX IF NOT EXISTS uq_ad_orders_request
    ON ad_orders (owner_tg_uid, request_key) WHERE request_key <> '';
CREATE INDEX IF NOT EXISTS idx_ad_orders_status_created ON ad_orders (status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_ad_orders_owner_created ON ad_orders (owner_tg_uid, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_ad_orders_slot_status ON ad_orders (slot_id, status);
CREATE INDEX IF NOT EXISTS idx_ad_orders_live ON ad_orders (status, ends_at);

-- 搜索广告投放影子：预付费订单不按千次扣钱包，仍统计展示/点击供竞价质量与审计
ALTER TABLE ad_campaigns ADD COLUMN IF NOT EXISTS prepaid BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE ad_campaigns ADD COLUMN IF NOT EXISTS order_id BIGINT;
CREATE UNIQUE INDEX IF NOT EXISTS uq_ad_campaigns_order ON ad_campaigns (order_id) WHERE order_id IS NOT NULL;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint
        WHERE conname = 'ad_campaigns_placement_check'
          AND pg_get_constraintdef(oid) LIKE '%search_top%'
    ) THEN
        ALTER TABLE ad_campaigns DROP CONSTRAINT IF EXISTS ad_campaigns_placement_check;
        ALTER TABLE ad_campaigns ADD CONSTRAINT ad_campaigns_placement_check CHECK (
            placement IN ('top_keyword', 'button_sponsor', 'inline_top', 'brand', 'search_top')
        );
    END IF;
END $$;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint
        WHERE conname = 'wallet_transactions_tx_kind_check'
          AND pg_get_constraintdef(oid) LIKE '%ad_purchase%'
    ) THEN
        ALTER TABLE wallet_transactions DROP CONSTRAINT IF EXISTS wallet_transactions_tx_kind_check;
        ALTER TABLE wallet_transactions ADD CONSTRAINT wallet_transactions_tx_kind_check CHECK (
            tx_kind IN (
                'usdt_deposit', 'admin_credit', 'admin_debit', 'ad_spend', 'group_uv_reward',
                'earning_to_ad_swap', 'withdraw_request', 'withdraw_refund',
                'promo_reward', 'invite_reward', 'search_reward', 'channel_revenue', 'earning_clawback',
                'ad_purchase', 'ad_refund'
            )
        );
    END IF;
END $$;

-- 默认 6 类广告位（SOSO 业务目录）；初始关闭，由后台配置价格/目标/分成后启用
INSERT INTO ad_slots (slot_key, name, kind, description, price_cents, duration_days, capacity, target_chat, revenue_share_bps, enabled)
VALUES
  ('keyword_rank', '关键词排名广告', 'keyword_rank', '按关键词排名展示的搜索广告', 1000, 7, 20, '', 0, FALSE),
  ('brand_cert', '品牌认证广告', 'brand_cert', '品牌词泛匹配展示的认证广告', 50000, 90, 5, '', 0, FALSE),
  ('search_top_carousel', '搜索结果顶部轮播广告', 'search_top_carousel', '搜索结果顶部轮播展示', 5000, 7, 3, '', 0, FALSE),
  ('search_bottom_button', '搜索结果底部按钮广告', 'search_bottom_button', '搜索结果底部按钮展示', 3000, 7, 3, '', 0, FALSE),
  ('group_pinned_carousel', '群组置顶轮播广告', 'group_pinned_carousel', '在目标群组置顶展示，群主按比例分成', 2000, 7, 1, '', 0, FALSE),
  ('channel_ad', '频道广告', 'channel_ad', '在目标频道投放展示，频道主按比例分成', 2000, 7, 3, '', 0, FALSE)
ON CONFLICT (slot_key) DO NOTHING;

-- 营销中心 6 个按钮携带统一目录 kind 参数（仍指向同一 capability，单一实现）
UPDATE menu_items
SET payload = jsonb_set(COALESCE(payload, '{}'::jsonb), '{args}', to_jsonb(CASE label
    WHEN '关键词排名广告' THEN 'keyword_rank'
    WHEN '品牌认证广告' THEN 'brand_cert'
    WHEN '搜索结果顶部轮播广告' THEN 'search_top_carousel'
    WHEN '搜索结果底部按钮' THEN 'search_bottom_button'
    WHEN '群组置顶轮播广告' THEN 'group_pinned_carousel'
    WHEN '频道广告' THEN 'channel_ad'
    ELSE label END))
WHERE kind = 'capability'
  AND payload->>'capability' = 'ads.center'
  AND label IN ('关键词排名广告', '品牌认证广告', '搜索结果顶部轮播广告', '搜索结果底部按钮', '群组置顶轮播广告', '频道广告');
