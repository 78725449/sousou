-- ============================================================================
-- 0040: 统一收益引擎 — 邀请归因、收益流水来源与类型、结算索引
-- 原则：复用 wallet_transactions（append-only）与 search_tasks，不新建平行收益表。
-- ============================================================================

-- 两级邀请归因（first-touch，永久归属）
CREATE TABLE IF NOT EXISTS referrals (
    invitee_uid BIGINT PRIMARY KEY,
    inviter_uid BIGINT NOT NULL,
    grand_uid BIGINT,
    source_bot_username TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_referrals_inviter ON referrals (inviter_uid);
CREATE INDEX IF NOT EXISTS idx_referrals_grand ON referrals (grand_uid) WHERE grand_uid IS NOT NULL;

-- 流水来源引用（群 ID / 好友 uid / 任务名 / bot username 等），用于聚合与审计
ALTER TABLE wallet_transactions ADD COLUMN IF NOT EXISTS source_ref TEXT NOT NULL DEFAULT '';
-- 收益归属自然日（北京时间），日上限按此列统计，避免跨日补结时口径漂移
ALTER TABLE wallet_transactions ADD COLUMN IF NOT EXISTS earning_day DATE;
CREATE INDEX IF NOT EXISTS idx_wallet_tx_kind_created ON wallet_transactions (tx_kind, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_wallet_tx_user_kind_day
    ON wallet_transactions (tg_user_id, tx_kind, earning_day);

-- 收益类流水类型（admin_credit / admin_debit 仅用于后台人工调账）
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint
        WHERE conname = 'wallet_transactions_tx_kind_check'
          AND pg_get_constraintdef(oid) LIKE '%promo_reward%'
    ) THEN
        ALTER TABLE wallet_transactions DROP CONSTRAINT IF EXISTS wallet_transactions_tx_kind_check;
        ALTER TABLE wallet_transactions ADD CONSTRAINT wallet_transactions_tx_kind_check CHECK (
            tx_kind IN (
                'usdt_deposit', 'admin_credit', 'admin_debit', 'ad_spend', 'group_uv_reward',
                'earning_to_ad_swap', 'withdraw_request', 'withdraw_refund',
                'promo_reward', 'invite_reward', 'search_reward', 'channel_revenue', 'earning_clawback'
            )
        );
    END IF;
END $$;

-- 历史推广任务奖励（原走 admin_credit 且 tx_id 为 promo:<uid>:<kind>:<day>）归一到专属类型
UPDATE wallet_transactions
SET tx_kind = 'promo_reward',
    source_ref = split_part(tx_id, ':', 3)
WHERE tx_kind = 'admin_credit'
  AND tx_id LIKE 'promo:%';

-- 收益结算读取 search_tasks（有效搜索/去重用户）的覆盖索引
CREATE INDEX IF NOT EXISTS idx_search_tasks_user_created
    ON search_tasks (tg_user_id, created_at) WHERE tg_user_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_search_tasks_group_created
    ON search_tasks (source_group_id, created_at) WHERE source_group_id IS NOT NULL;

-- 赚钱 → 关注官方频道：指向可领取奖励的独立页面（原为官方公告页）
UPDATE menu_items
SET payload = '{"page":"earn_follow"}'::jsonb,
    kind = 'builtin'
WHERE label = '关注官方频道'
  AND kind = 'builtin'
  AND payload->>'page' = 'help_announce';
