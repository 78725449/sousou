-- ============================================================================
-- 0060: 收口旧版 `page` 菜单 kind
-- - 历史 kind='page' 节点统一转为 builtin + payload.page='help'
-- - 新建/编辑 API 不再接受 kind='page'（见 sousou-admin console/menu.rs）
-- ============================================================================

UPDATE menu_items
SET kind = 'builtin',
    payload = jsonb_set(COALESCE(payload, '{}'::jsonb), '{page}', '"help"'::jsonb, true),
    updated_at = NOW()
WHERE kind = 'page';