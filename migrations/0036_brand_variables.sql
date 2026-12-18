-- ============================================================================
-- 0036: 品牌变量化 + 旧群设置命令清理
-- - app_settings 预留品牌配置（后台「系统设置」后续可改，未配置时 Bot 用默认值）
-- - 菜单树文本中的「搜搜 / @sousou_vip_bot」改为 {brand} / {backup} 模板
-- - 旧 /group_settings 文案统一为 /config
-- ============================================================================

INSERT INTO app_settings (key, value) VALUES
    ('brand_name', '"搜搜"'::jsonb),
    ('brand_latin', '"SouSou"'::jsonb),
    ('brand_official_channel', '"@sousou_cn"'::jsonb),
    ('brand_backup_bot', '"@sousou_vip_bot"'::jsonb)
ON CONFLICT (key) DO NOTHING;

UPDATE menu_items
SET label = REPLACE(label, '搜搜', '{brand}'), updated_at = NOW()
WHERE label LIKE '%搜搜%';

UPDATE menu_items
SET body_text = REPLACE(REPLACE(REPLACE(body_text, '搜搜', '{brand}'), '@sousou_vip_bot', '{backup}'), '/group_settings', '/config'),
    updated_at = NOW()
WHERE body_text LIKE '%搜搜%'
   OR body_text LIKE '%@sousou_vip_bot%'
   OR body_text LIKE '%/group_settings%';
