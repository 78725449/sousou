-- 0007: provider-agnostic payment orders (EPUSDT / GM Pay first provider)
CREATE TABLE IF NOT EXISTS payment_orders (
    order_id TEXT PRIMARY KEY,
    tg_user_id BIGINT NOT NULL,
    provider TEXT NOT NULL,
    amount_cents BIGINT NOT NULL CHECK (amount_cents > 0),
    fiat_currency TEXT NOT NULL,
    fiat_amount DOUBLE PRECISION NOT NULL,
    token TEXT NOT NULL,
    network TEXT NOT NULL,
    trade_id TEXT UNIQUE,
    payment_url TEXT,
    receive_address TEXT,
    block_transaction_id TEXT,
    status TEXT NOT NULL DEFAULT 'created' CHECK (status IN ('created','pending','paid','expired','failed')),
    paid_cents BIGINT NOT NULL DEFAULT 0,
    error TEXT,
    raw_create JSONB,
    raw_callback JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ,
    paid_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS idx_payment_orders_user ON payment_orders (tg_user_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_payment_orders_status ON payment_orders (status, created_at DESC);
