-- ============================================================================
-- 0029: 协议号调度池 — 账号角色与主动冷却
-- 角色：resident（私密群/采集）、similar（相似频道）、listener（搜索群监听）、
--       executor（关键词执行）、executor_reserved（用户搜索预留执行槽）。
-- ============================================================================

ALTER TABLE crawler_accounts
    ADD COLUMN IF NOT EXISTS roles TEXT[] NOT NULL DEFAULT '{resident,similar}',
    ADD COLUMN IF NOT EXISTS cooldown_until TIMESTAMPTZ;

UPDATE crawler_accounts
   SET roles = '{resident,similar}'::text[]
 WHERE roles IS NULL OR cardinality(roles) = 0;