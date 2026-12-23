-- ============================================================================
-- 0058: RI-02 adapter health & circuit breaker (shared across nodes)
--   - one row per adapter key (`source:<kind>` / `fetch:<channel>`)
--   - state transitions are performed in core pure functions under row lock
-- ============================================================================

CREATE TABLE IF NOT EXISTS adapter_health (
    adapter_key TEXT PRIMARY KEY,
    state TEXT NOT NULL DEFAULT 'healthy' CHECK (state IN ('healthy', 'open', 'half_open')),
    consecutive_failures INTEGER NOT NULL DEFAULT 0,
    total_successes BIGINT NOT NULL DEFAULT 0,
    total_failures BIGINT NOT NULL DEFAULT 0,
    last_error TEXT NOT NULL DEFAULT '',
    last_success_at TIMESTAMPTZ,
    last_failure_at TIMESTAMPTZ,
    circuit_open_until TIMESTAMPTZ,
    probe_until TIMESTAMPTZ,
    probe_owner TEXT NOT NULL DEFAULT '',
    last_node TEXT NOT NULL DEFAULT '',
    version BIGINT NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_adapter_health_state ON adapter_health (state);