-- ============================================================================
-- 0037: Bot 默认菜单对齐 SOSO 实测版 + 清理 maotan/占位入口
-- - 根菜单严格 8 个入口：热搜/发现、群频道榜/我的、帮助/赚钱、群组管理/频道管理
-- - 群组/频道管理的“添加”按钮改由 render_me_assets 动态渲染（删除静态子节点）
-- - 旧占位子菜单（即将上线/请在后台创建广告）统一改为 capability 节点 → planned_page
-- ============================================================================

UPDATE menu_items
SET label = '群频道榜', updated_at = NOW()
WHERE parent_id IS NULL AND kind = 'ranking_index' AND label IN ('排行榜', '群频道榜');

UPDATE menu_items
SET label = '群组管理', icon = '👥', kind = 'builtin',
    payload = '{"page":"me_assets_group"}'::jsonb, body_text = '', updated_at = NOW()
WHERE parent_id IS NULL AND kind = 'action' AND payload->>'action' = 'add_to_group';

UPDATE menu_items
SET label = '频道管理', icon = '📣', kind = 'builtin',
    payload = '{"page":"me_assets_channel"}'::jsonb, body_text = '', updated_at = NOW()
WHERE parent_id IS NULL AND kind = 'action' AND payload->>'action' = 'add_to_channel';

INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT NULL, 3, 10, '群组管理', '👥', '', 'builtin', '{"page":"me_assets_group"}'::jsonb
WHERE NOT EXISTS (
    SELECT 1 FROM menu_items
    WHERE parent_id IS NULL AND kind = 'builtin' AND payload->>'page' = 'me_assets_group'
);

INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT NULL, 3, 20, '频道管理', '📣', '', 'builtin', '{"page":"me_assets_channel"}'::jsonb
WHERE NOT EXISTS (
    SELECT 1 FROM menu_items
    WHERE parent_id IS NULL AND kind = 'builtin' AND payload->>'page' = 'me_assets_channel'
);

-- 删除群组/频道管理节点下的静态添加子节点（页面内动态渲染，所有入口一致）
DELETE FROM menu_items c
USING menu_items p
WHERE c.parent_id = p.id
  AND p.kind = 'builtin'
  AND p.payload->>'page' IN ('me_assets_group', 'me_assets_channel')
  AND c.kind = 'action'
  AND c.payload->>'action' IN ('add_to_group', 'add_to_channel');

-- 占位子菜单 → capability 节点（点击由 planned_page 统一渲染）
UPDATE menu_items
SET kind = 'capability', payload = '{"capability":"ads.center"}'::jsonb, body_text = '', updated_at = NOW()
WHERE kind = 'submenu'
  AND label IN ('关键词排名广告','品牌认证广告','搜索结果顶部轮播广告','搜索结果底部按钮','群组置顶轮播广告','频道广告');

UPDATE menu_items
SET kind = 'capability', payload = '{"capability":"ads.coupon"}'::jsonb, body_text = '', updated_at = NOW()
WHERE kind = 'submenu' AND label = '营销优惠码';

UPDATE menu_items
SET kind = 'capability', payload = '{"capability":"me.recharge.okpay"}'::jsonb, body_text = '', updated_at = NOW()
WHERE kind = 'submenu' AND label = 'Okpay 付款';

UPDATE menu_items
SET kind = 'capability', payload = '{"capability":"growth.boost"}'::jsonb, body_text = '', updated_at = NOW()
WHERE kind = 'submenu' AND label = '付费放大';

UPDATE menu_items
SET kind = 'capability', payload = '{"capability":"growth.botgram"}'::jsonb, body_text = '', updated_at = NOW()
WHERE kind = 'submenu' AND label = 'Botgram变现';

UPDATE menu_items
SET kind = 'capability', payload = '{"capability":"invite.tiers"}'::jsonb, body_text = '', updated_at = NOW()
WHERE kind = 'submenu' AND label IN ('佣金账单','下级列表');

UPDATE menu_items
SET kind = 'capability', payload = '{"capability":"wallet.withdraw"}'::jsonb, body_text = '', updated_at = NOW()
WHERE kind = 'submenu' AND label = '申请提现';

UPDATE menu_items
SET kind = 'capability', payload = '{"capability":"invite.leaderboard"}'::jsonb, body_text = '', updated_at = NOW()
WHERE kind = 'submenu' AND label = '今日邀请排行榜';

UPDATE menu_items
SET kind = 'capability', payload = '{"capability":"invite.bonus"}'::jsonb, body_text = '', updated_at = NOW()
WHERE kind = 'submenu' AND label IN ('红利计划1','红利计划2');

-- 帮助 → 群主管理：按钮名对齐 SOSO「管理命令」
UPDATE menu_items
SET label = '管理命令', icon = '⚙️',
    body_text = E'管理员常用命令\n/config 打开群设置 · /stats 查看统计\n/warn 警告 · /mute 10m 禁言\n/ban 封禁 · /del 删除消息',
    updated_at = NOW()
WHERE kind = 'submenu' AND label = '群设置指令';

-- 帮助 → 搜索教程：SOSO 同款「贴纸库」入口（Planned 能力）
INSERT INTO menu_items (parent_id, slot, sort, label, icon, body_text, kind, payload)
SELECT p.id, 0, 30, '贴纸库', '😀', '', 'capability', '{"capability":"nav.stickers"}'::jsonb
FROM menu_items p
WHERE p.kind = 'builtin' AND p.payload->>'page' = 'help_search'
  AND NOT EXISTS (SELECT 1 FROM menu_items c WHERE c.parent_id = p.id AND c.label = '贴纸库');

-- 我的子按钮排版对齐 SOSO：营销中心|充值 / 邀请好友 / 增长台 / 群组管理|频道管理
UPDATE menu_items c SET slot = 0, sort = 20, updated_at = NOW()
FROM menu_items p
WHERE c.parent_id = p.id AND p.kind = 'builtin' AND p.payload->>'page' = 'me_overview' AND c.label = '充值';
UPDATE menu_items c SET slot = 1, sort = 10, updated_at = NOW()
FROM menu_items p
WHERE c.parent_id = p.id AND p.kind = 'builtin' AND p.payload->>'page' = 'me_overview' AND c.label = '邀请好友';

-- 帮助子按钮排版对齐 SOSO：搜索教程|收录教程 / 群主管理|增长曝光 / 营销中心|赚钱 / 常用命令|联系客服 / 官方公告
UPDATE menu_items c SET slot = 2, sort = 10, updated_at = NOW()
FROM menu_items p
WHERE c.parent_id = p.id AND p.kind = 'builtin' AND p.payload->>'page' = 'help' AND c.label = '营销中心';
UPDATE menu_items c SET slot = 2, sort = 20, updated_at = NOW()
FROM menu_items p
WHERE c.parent_id = p.id AND p.kind = 'builtin' AND p.payload->>'page' = 'help' AND c.label = '赚钱';
UPDATE menu_items c SET slot = 3, sort = 10, updated_at = NOW()
FROM menu_items p
WHERE c.parent_id = p.id AND p.kind = 'builtin' AND p.payload->>'page' = 'help' AND c.label = '常用命令';
UPDATE menu_items c SET slot = 3, sort = 20, updated_at = NOW()
FROM menu_items p
WHERE c.parent_id = p.id AND p.kind = 'builtin' AND p.payload->>'page' = 'help' AND c.label = '联系客服';
UPDATE menu_items c SET slot = 4, sort = 10, updated_at = NOW()
FROM menu_items p
WHERE c.parent_id = p.id AND p.kind = 'builtin' AND p.payload->>'page' = 'help' AND c.label = '官方公告';
