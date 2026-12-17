-- ============================================================================
-- 0035: Bot 主菜单升级为多级菜单树
-- - menu_items 增加 parent_id（NULL = 根菜单）与 body_text（自定义子菜单正文）
-- - 现有根菜单的「我的 / 帮助 / 赚钱」升级为内置页面节点（builtin），子按钮来自树
-- - 预置「我的 / 帮助 / 赚钱」的静态层级（动态数据页面仍由内置渲染器提供）
-- ============================================================================

ALTER TABLE menu_items
    ADD COLUMN IF NOT EXISTS parent_id BIGINT REFERENCES menu_items(id) ON DELETE CASCADE;
ALTER TABLE menu_items
    ADD COLUMN IF NOT EXISTS body_text TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_menu_items_parent ON menu_items(parent_id, slot, sort, id);

-- 根菜单：旧的 action/page 快捷方式升级为可挂子按钮的 builtin 页面节点
UPDATE menu_items
SET kind = 'builtin', payload = '{"page":"me_overview"}'::jsonb, updated_at = NOW()
WHERE parent_id IS NULL AND kind = 'action' AND payload->>'action' = 'me';
UPDATE menu_items
SET kind = 'builtin', payload = '{"page":"help"}'::jsonb, updated_at = NOW()
WHERE parent_id IS NULL AND kind = 'page';
UPDATE menu_items
SET kind = 'builtin', payload = '{"page":"earn"}'::jsonb, updated_at = NOW()
WHERE parent_id IS NULL AND kind = 'action' AND payload->>'action' = 'earn';

-- 我的（me_overview）子按钮
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 0, 10, '营销中心', '📈', '', 'builtin', '{"page":"me_marketing"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '营销中心') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 1, 10, '充值', '💳', '', 'builtin', '{"page":"me_recharge"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '充值') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 1, 20, '邀请好友', '📨', '', 'builtin', '{"page":"me_invite"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '邀请好友') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 2, 10, '搜搜增长台', '🚀', '', 'builtin', '{"page":"me_growth"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '搜搜增长台') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 3, 10, '群组管理', '👥', '', 'builtin', '{"page":"me_assets_group"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '群组管理') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 3, 20, '频道管理', '📣', '', 'builtin', '{"page":"me_assets_channel"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '频道管理') LIMIT 1;

-- 帮助（help）子按钮
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 0, 10, '搜索教程', '🔍', '', 'builtin', '{"page":"help_search"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'help'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '搜索教程') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 0, 20, '收录教程', '📥', '', 'builtin', '{"page":"help_index"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'help'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '收录教程') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 1, 10, '群主管理', '🛡', '', 'builtin', '{"page":"help_admin"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'help'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '群主管理') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 1, 20, '增长曝光', '📈', '', 'builtin', '{"page":"help_growth"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'help'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '增长曝光') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 2, 10, '常用命令', '⌨️', '', 'builtin', '{"page":"help_commands"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'help'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '常用命令') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 2, 20, '官方公告', '📰', '', 'builtin', '{"page":"help_announce"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'help'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '官方公告') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 3, 10, '联系客服', '📞', '请联系客服：私聊 @sousou_vip_bot，或在本 Bot 内发送 /report 留言。', 'submenu', '{}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'help'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '联系客服') LIMIT 1;

-- 赚钱（earn）子按钮
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 0, 10, '一键分享赚 USDT', '🎁', '', 'builtin', '{"page":"earn_share"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'earn'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '一键分享赚 USDT') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 1, 10, '邀请好友', '📨', '', 'builtin', '{"page":"earn_invite"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'earn'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '邀请好友') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 2, 10, '个人简介奖励', '🏅', '', 'builtin', '{"page":"earn_bio"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'earn'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '个人简介奖励') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 2, 20, '昵称奖励', '🏷', '', 'builtin', '{"page":"earn_badge"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'earn'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '昵称奖励') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 3, 10, '关注官方频道', '📢', '', 'builtin', '{"page":"help_announce"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'earn'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '关注官方频道') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 4, 10, '添加到群组', '➕', '', 'action', '{"action":"add_to_group"}'::jsonb
FROM menu_items p WHERE p.parent_id IS NULL AND p.payload->>'page' = 'earn'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '添加到群组') LIMIT 1;

-- 营销中心（me_marketing）子按钮：6 类广告（自定义子菜单）
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT c.id, 0, 10, '关键词排名广告', '🥇', '🥇 关键词排名广告

请在管理后台创建广告计划。', 'submenu', '{}'::jsonb
FROM menu_items c JOIN menu_items p ON c.parent_id = p.id
WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview' AND c.label = '营销中心'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = c.id AND g.label = '关键词排名广告') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT c.id, 1, 10, '品牌认证广告', '🔵', '🔵 品牌认证广告

请在管理后台创建广告计划。', 'submenu', '{}'::jsonb
FROM menu_items c JOIN menu_items p ON c.parent_id = p.id
WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview' AND c.label = '营销中心'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = c.id AND g.label = '品牌认证广告') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT c.id, 2, 10, '搜索结果顶部轮播广告', '🔍', '🔍 搜索结果顶部轮播广告

请在管理后台创建广告计划。', 'submenu', '{}'::jsonb
FROM menu_items c JOIN menu_items p ON c.parent_id = p.id
WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview' AND c.label = '营销中心'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = c.id AND g.label = '搜索结果顶部轮播广告') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT c.id, 3, 10, '搜索结果底部按钮', '⚪', '⚪ 搜索结果底部按钮

请在管理后台创建广告计划。', 'submenu', '{}'::jsonb
FROM menu_items c JOIN menu_items p ON c.parent_id = p.id
WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview' AND c.label = '营销中心'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = c.id AND g.label = '搜索结果底部按钮') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT c.id, 4, 10, '群组置顶轮播广告', '📌', '📌 群组置顶轮播广告

请在管理后台创建广告计划。', 'submenu', '{}'::jsonb
FROM menu_items c JOIN menu_items p ON c.parent_id = p.id
WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview' AND c.label = '营销中心'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = c.id AND g.label = '群组置顶轮播广告') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT c.id, 5, 10, '频道广告', '📣', '📣 频道广告

请在管理后台创建广告计划。', 'submenu', '{}'::jsonb
FROM menu_items c JOIN menu_items p ON c.parent_id = p.id
WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview' AND c.label = '营销中心'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = c.id AND g.label = '频道广告') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT c.id, 6, 10, '充值', '💳', '', 'builtin', '{"page":"me_recharge"}'::jsonb
FROM menu_items c JOIN menu_items p ON c.parent_id = p.id
WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview' AND c.label = '营销中心'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = c.id AND g.label = '充值') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT c.id, 6, 20, '历史账单', '📜', '', 'builtin', '{"page":"me_bills"}'::jsonb
FROM menu_items c JOIN menu_items p ON c.parent_id = p.id
WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview' AND c.label = '营销中心'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = c.id AND g.label = '历史账单') LIMIT 1;
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT c.id, 7, 10, '营销优惠码', '🎫', '营销优惠码即将上线', 'submenu', '{}'::jsonb
FROM menu_items c JOIN menu_items p ON c.parent_id = p.id
WHERE p.parent_id IS NULL AND p.payload->>'page' = 'me_overview' AND c.label = '营销中心'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = c.id AND g.label = '营销优惠码') LIMIT 1;

-- 所有充值节点（我的 → 充值、营销中心 → 充值）挂 USDT / Okpay
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT r.id, 0, 10, 'USDT (TRC20)', '⚪', '', 'builtin', '{"page":"me_usdt"}'::jsonb
FROM menu_items r
WHERE r.payload->>'page' = 'me_recharge'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = r.id AND g.label = 'USDT (TRC20)');
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT r.id, 0, 20, 'Okpay 付款', '💰', 'Okpay 付款即将上线，请选择 USDT (TRC20)。', 'submenu', '{}'::jsonb
FROM menu_items r
WHERE r.payload->>'page' = 'me_recharge'
  AND NOT EXISTS (SELECT 1 FROM menu_items g WHERE g.parent_id = r.id AND g.label = 'Okpay 付款');