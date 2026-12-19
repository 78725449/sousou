-- ============================================================================
-- 0042: 广告订单待支付状态（仅落地已完成产品决策：订单确认页 + 余额感知支付）
-- 背景：SOSO 实测标准层的产品模型仍未验证；本迁移不新增广告产品字段/SKU，
-- 只把订单生命周期补成：pending_payment -> pending_review -> ...
-- 未支付订单不占用名额、不扣款；支付时再次校验名额与余额并幂等扣款。
-- ============================================================================

ALTER TABLE ad_orders DROP CONSTRAINT IF EXISTS ad_orders_status_check;
ALTER TABLE ad_orders ADD CONSTRAINT ad_orders_status_check CHECK (status IN (
    'pending_payment', 'pending_review', 'dispatching', 'delivery_issue',
    'active', 'completed', 'rejected', 'refunded'
));
