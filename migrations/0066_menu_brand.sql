-- ============================================================================
-- 0066: menu = brand（多品牌系统）
-- - menus: 一个菜单 = 一个品牌（brand_name 唯一，选择器显示名 = 品牌名 = {品牌} 展开值）
-- - menu_revisions: 按 menu_id 的版本历史（发布/回滚追加版本）
-- - bot_menu_bindings: 系统 BOT -> 菜单（克隆 BOT 无行走父 BOT 继承，最终回退主菜单）
-- 从旧 0061 的 bot_menus（按 bot_username 存）平滑迁移，然后删除旧表（唯一实现）。
-- ============================================================================

CREATE TABLE IF NOT EXISTS menus (
    id BIGSERIAL PRIMARY KEY,
    brand_name TEXT NOT NULL UNIQUE,
    official_channel TEXT NOT NULL DEFAULT '',
    menu_button TEXT NOT NULL DEFAULT '',
    draft_doc JSONB NOT NULL DEFAULT '{}'::jsonb,
    published_revision_id BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_by BIGINT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS menu_revisions (
    id BIGSERIAL PRIMARY KEY,
    menu_id BIGINT NOT NULL REFERENCES menus(id) ON DELETE CASCADE,
    version_no INT NOT NULL,
    doc JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    published_at TIMESTAMPTZ,
    published_by BIGINT,
    note TEXT NOT NULL DEFAULT '',
    UNIQUE (menu_id, version_no)
);

CREATE INDEX IF NOT EXISTS idx_menu_revisions_menu_version
    ON menu_revisions (menu_id, version_no DESC);

CREATE TABLE IF NOT EXISTS bot_menu_bindings (
    bot_username TEXT PRIMARY KEY,
    menu_id BIGINT NOT NULL REFERENCES menus(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- 迁移旧数据：每个 bot_menus 行 -> 一条 menus。
-- 品牌字段取全局 app_settings（缺失回退默认值）；第一条用原品牌名，其余加 " · @bot" 保证 brand_name 唯一。
DO $$
DECLARE
    rec RECORD;
    seq INT := 0;
    base_name TEXT;
    base_channel TEXT;
    base_button TEXT;
    new_menu_id BIGINT;
    row_name TEXT;
BEGIN
    IF to_regclass('public.bot_menus') IS NOT NULL THEN
        SELECT COALESCE(NULLIF(TRIM(value #>> '{}'), ''), '搜搜')
          INTO base_name
          FROM app_settings WHERE key = 'brand_name';
        base_name := COALESCE(base_name, '搜搜');
        SELECT COALESCE(value #>> '{}', '')
          INTO base_channel
          FROM app_settings WHERE key = 'brand_official_channel';
        base_channel := COALESCE(base_channel, '');
        SELECT COALESCE(value #>> '{}', '')
          INTO base_button
          FROM app_settings WHERE key = 'brand_menu_button';
        base_button := COALESCE(base_button, '');

        FOR rec IN
            SELECT bot_username, draft_doc, published_revision_id, created_at, updated_by, updated_at
              FROM bot_menus
             ORDER BY created_at ASC, bot_username ASC
        LOOP
            seq := seq + 1;
            IF seq = 1 THEN
                row_name := base_name;
            ELSE
                row_name := base_name || ' · @' || LOWER(LTRIM(BTRIM(rec.bot_username), '@'));
            END IF;
            INSERT INTO menus (brand_name, official_channel, menu_button, draft_doc, created_at, updated_by, updated_at)
            VALUES (row_name, base_channel, base_button, COALESCE(rec.draft_doc, '{}'::jsonb),
                    COALESCE(rec.created_at, NOW()), rec.updated_by, COALESCE(rec.updated_at, NOW()))
            RETURNING id INTO new_menu_id;

            IF to_regclass('public.bot_menu_revisions') IS NOT NULL THEN
                INSERT INTO menu_revisions (menu_id, version_no, doc, created_at, updated_at, published_at, published_by, note)
                SELECT new_menu_id, r.version_no, r.doc, r.created_at, r.updated_at, r.published_at, r.published_by, r.note
                  FROM bot_menu_revisions r
                 WHERE LOWER(r.bot_username) = LOWER(rec.bot_username)
                ON CONFLICT (menu_id, version_no) DO NOTHING;

                -- 保留 published 指针：旧表按 revision id 指，新表按 (menu_id, version_no) 重新定位；
                -- 不搬这个指针，已发布的旧菜单迁移后会变成「未发布」，Published 模式解析为空菜单。
                UPDATE menus m
                   SET published_revision_id = nr.id
                  FROM bot_menu_revisions old_r
                  JOIN menu_revisions nr
                    ON nr.menu_id = new_menu_id
                   AND nr.version_no = old_r.version_no
                 WHERE old_r.id = rec.published_revision_id
                   AND m.id = new_menu_id;
            END IF;

            -- 绑定 key 归一（trim / 去前导 @ / 小写），与存储层 get/set_bot_menu_binding 同口径。
            INSERT INTO bot_menu_bindings (bot_username, menu_id, created_at, updated_at)
            VALUES (LOWER(LTRIM(BTRIM(rec.bot_username), '@')), new_menu_id,
                    COALESCE(rec.updated_at, NOW()), COALESCE(rec.updated_at, NOW()))
            ON CONFLICT (bot_username) DO UPDATE SET menu_id = EXCLUDED.menu_id, updated_at = NOW();
        END LOOP;
    END IF;
END $$;

-- 旧的品牌全局 key 不再被读取（品牌字段已随菜单走），清理避免误导。
DELETE FROM app_settings WHERE key IN ('brand_name', 'brand_latin', 'brand_official_channel', 'brand_backup_bot', 'brand_menu_button');

DROP TABLE IF EXISTS bot_menu_revisions;
DROP TABLE IF EXISTS bot_menus;
