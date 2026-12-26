-- 0064: X-14 —— 一个用户在一个支付渠道上「同时只能有一个 open 单」。
--
-- `find_open_payment_order` 的语义本来就是「找这个用户 + 渠道下最新的、还开着（created/pending）、
-- 且还没过 15 分钟窗口的那一单」，`create_order` 也据此复用既有单。但这个「只复用不新建」的
-- 判断是先读后写，并发双击（或网关回调重试）时两次请求都能读到「没有 open 单」，
-- 于是各建一单 —— 用户拿到两个支付链接，容易重复付款。
--
-- 这里用 partial unique index 把「同时只能有一个 open 单」交给数据库来守：
--   * 只对 open 状态（created/pending）生效，paid/expired/failed 的历史单不受限；
--   * 只约束 (tg_user_id, provider, amount_cents)，同额并发双击会被挡住，
--     不同金额的下单互不影响；
--   * 键里带上 payment_url IS NOT NULL —— 只有「已经拿到支付链接」的单才算 open，
--     `create_order` 先插入 created/无链接的占位行，再回填 payment_url，这两步不能自相冲突。
-- 冲突时 `create_order` 重读 `find_open_payment_order` 返回既有单。
--
-- 幂等：IF NOT EXISTS；建索引前先清掉历史脏数据（同一 (user, provider, amount) 下多余的开单
-- 标记为 expired，只保留最新的一条），保证老库升级不会因既有重复数据而失败。
UPDATE payment_orders o
SET status = 'expired',
    error = COALESCE(o.error, 'duplicate open order collapsed by 0064')
WHERE o.status IN ('created', 'pending')
  AND o.payment_url IS NOT NULL
  AND EXISTS (
      SELECT 1 FROM payment_orders n
      WHERE n.status IN ('created', 'pending')
        AND n.payment_url IS NOT NULL
        AND n.tg_user_id = o.tg_user_id
        AND n.provider = o.provider
        AND n.amount_cents = o.amount_cents
        AND (n.created_at, n.order_id) > (o.created_at, o.order_id)
  );

CREATE UNIQUE INDEX IF NOT EXISTS idx_payment_orders_one_open_per_amount
    ON payment_orders (tg_user_id, provider, amount_cents)
    WHERE status IN ('created', 'pending') AND payment_url IS NOT NULL;
