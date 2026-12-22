-- 0055: D03 共享限速 / 冷却预算（跨节点账号租约、cooldown、flood wait、日配额计数）
CREATE TABLE IF NOT EXISTS rate_limit_budgets (
    key TEXT PRIMARY KEY,
    owner TEXT,
    lease_until TIMESTAMPTZ,
    status TEXT NOT NULL DEFAULT 'healthy',
    cooldown_until TIMESTAMPTZ,
    flood_wait_until TIMESTAMPTZ,
    window_day DATE,
    window_count INTEGER NOT NULL DEFAULT 0,
    last_used_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_rate_limit_budgets_owner
    ON rate_limit_budgets (owner, lease_until);
