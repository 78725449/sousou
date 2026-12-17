-- ============================================================================
-- 0034: Bot 菜单与榜单命名收口
-- - 移除 0017 种下的旧榜单定义，只保留 0021 的四榜（newcomer / channel / group / video）
-- - 内容榜统一展示为「内容榜」
-- - 主菜单种子文案同步为最新命名（群频道榜 -> 排行榜）
-- ============================================================================

DELETE FROM ranking_defs
WHERE key IN ('most_active_group', 'hot_updating_channel', 'new_quality');

UPDATE ranking_defs
SET title = '内容榜', updated_at = NOW()
WHERE key = 'video' AND title <> '内容榜';

UPDATE menu_items
SET label = '排行榜', updated_at = NOW()
WHERE kind = 'ranking_index' AND label = '群频道榜';