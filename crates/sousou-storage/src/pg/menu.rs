//! `menu` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl MenuStore for PostgresRedisStorage {
    async fn list_menus(&self) -> Result<Vec<Menu>> {
        let rows = sqlx::query(
            r#"SELECT m.id, m.brand_name, m.official_channel, m.menu_button, m.draft_doc,
                      m.published_revision_id, m.created_at, m.updated_by, m.updated_at,
                      r.version_no AS published_revision_no, r.doc AS published_doc
               FROM menus m
               LEFT JOIN menu_revisions r ON r.id = m.published_revision_id
               ORDER BY m.id ASC"#,
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_menu).collect())
    }

    async fn get_menu(&self, menu_id: i64) -> Result<Option<Menu>> {
        let row = sqlx::query(
            r#"SELECT m.id, m.brand_name, m.official_channel, m.menu_button, m.draft_doc,
                      m.published_revision_id, m.created_at, m.updated_by, m.updated_at,
                      r.version_no AS published_revision_no, r.doc AS published_doc
               FROM menus m
               LEFT JOIN menu_revisions r ON r.id = m.published_revision_id
               WHERE m.id = $1 LIMIT 1"#,
        )
        .bind(menu_id)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_menu))
    }

    async fn create_menu(
        &self,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        // §9.4：撞唯一 → `Storage("duplicate brand_name")`；无返回行即重名。
        let row = sqlx::query(
            r#"INSERT INTO menus (brand_name, official_channel, menu_button, updated_by)
               VALUES ($1, $2, $3, $4)
               ON CONFLICT (brand_name) DO NOTHING
               RETURNING id, brand_name, official_channel, menu_button, draft_doc,
                         published_revision_id, created_at, updated_by, updated_at"#,
        )
        .bind(brand_name.trim())
        .bind(official_channel.trim())
        .bind(menu_button.trim())
        .bind(updated_by)
        .fetch_optional(&self.pg)
        .await
        .map_err(menu_write_err)?;
        let Some(row) = row else {
            return Err(SousouError::Storage("duplicate brand_name".into()));
        };
        // `RETURNING` 没有 published_revision_no / published_doc 列（新菜单恒为 None）。
        Ok(row_to_menu(&row))
    }

    async fn update_menu_brand(
        &self,
        menu_id: i64,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        let row = sqlx::query(
            r#"UPDATE menus
                  SET brand_name = $2, official_channel = $3, menu_button = $4,
                      updated_by = $5, updated_at = NOW()
                WHERE id = $1
                RETURNING id, brand_name, official_channel, menu_button, draft_doc,
                          published_revision_id, created_at, updated_by, updated_at"#,
        )
        .bind(menu_id)
        .bind(brand_name.trim())
        .bind(official_channel.trim())
        .bind(menu_button.trim())
        .bind(updated_by)
        .fetch_optional(&self.pg)
        .await
        .map_err(menu_write_err)?;
        if row.is_none() {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        // `RETURNING` 不带 LEFT JOIN 的 published_revision_no / published_doc；
        // 走读路径补齐，与 memory 侧返回完整 Menu 的语义一致。
        self.get_menu(menu_id)
            .await?
            .ok_or_else(|| SousouError::NotFound(format!("menu {menu_id}")))
    }

    async fn save_menu_draft(
        &self,
        menu_id: i64,
        draft_doc: &serde_json::Value,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        let res = sqlx::query(
            r#"UPDATE menus
                  SET draft_doc = $2, updated_by = $3, updated_at = NOW()
                WHERE id = $1"#,
        )
        .bind(menu_id)
        .bind(draft_doc)
        .bind(updated_by)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        // 走既有读路径补齐 `published_revision_no` / `published_doc`（LEFT JOIN）。
        // 同 `self.get_wallet(...)` / `self.get_ad_campaign(...)` 的写法。
        self.get_menu(menu_id)
            .await?
            .ok_or_else(|| SousouError::NotFound(format!("menu {menu_id}")))
    }

    async fn publish_menu(
        &self,
        menu_id: i64,
        doc: &serde_json::Value,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('menu:' || $1::text)::bigint)")
            .bind(menu_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM menus WHERE id = $1")
            .bind(menu_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        if exists.is_none() {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        let version_no: i32 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(version_no), 0) + 1 FROM menu_revisions WHERE menu_id = $1",
        )
        .bind(menu_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let rev_row = sqlx::query(
            r#"INSERT INTO menu_revisions
                   (menu_id, version_no, doc, created_at, updated_at, published_at, published_by, note)
               VALUES ($1, $2, $3, NOW(), NOW(), NOW(), $4, $5)
               RETURNING *"#,
        )
        .bind(menu_id)
        .bind(version_no)
        .bind(doc)
        .bind(by)
        .bind(note.trim())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let revision = row_to_menu_revision(&rev_row);
        sqlx::query(
            r#"UPDATE menus
                  SET draft_doc = $2, published_revision_id = $3,
                      updated_by = $4, updated_at = NOW()
                WHERE id = $1"#,
        )
        .bind(menu_id)
        .bind(doc)
        .bind(revision.id)
        .bind(by)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(revision)
    }

    async fn list_menu_revisions(&self, menu_id: i64) -> Result<Vec<MenuRevision>> {
        let rows = sqlx::query(
            "SELECT * FROM menu_revisions WHERE menu_id = $1 ORDER BY version_no DESC",
        )
        .bind(menu_id)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_menu_revision).collect())
    }

    async fn rollback_menu(
        &self,
        menu_id: i64,
        version_no: i32,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision> {
        let doc: Option<serde_json::Value> = sqlx::query_scalar(
            "SELECT doc FROM menu_revisions WHERE menu_id = $1 AND version_no = $2 LIMIT 1",
        )
        .bind(menu_id)
        .bind(version_no)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        let doc = doc.ok_or_else(|| {
            SousouError::NotFound(format!("menu revision {version_no} for menu {menu_id}"))
        })?;
        let note = if note.trim().is_empty() {
            format!("回滚到 v{version_no}")
        } else {
            note.trim().to_string()
        };
        self.publish_menu(menu_id, &doc, by, &note).await
    }

    async fn get_bot_menu_binding(&self, bot_username: &str) -> Result<Option<i64>> {
        let cleaned = normalize_public_username(bot_username);
        let menu_id: Option<i64> = sqlx::query_scalar(
            "SELECT menu_id FROM bot_menu_bindings WHERE LOWER(bot_username) = LOWER($1) LIMIT 1",
        )
        .bind(&cleaned)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(menu_id)
    }

    async fn set_bot_menu_binding(
        &self,
        bot_username: &str,
        menu_id: Option<i64>,
    ) -> Result<bool> {
        let cleaned = normalize_public_username(bot_username);
        let Some(menu_id) = menu_id else {
            sqlx::query(
                "DELETE FROM bot_menu_bindings WHERE LOWER(bot_username) = LOWER($1)",
            )
            .bind(&cleaned)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
            return Ok(true);
        };
        let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM menus WHERE id = $1")
            .bind(menu_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        if exists.is_none() {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        sqlx::query(
            r#"INSERT INTO bot_menu_bindings (bot_username, menu_id)
               VALUES ($1, $2)
               ON CONFLICT (bot_username) DO UPDATE SET
                   menu_id = EXCLUDED.menu_id,
                   updated_at = NOW()"#,
        )
        .bind(&cleaned)
        .bind(menu_id)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(true)
    }

    async fn list_bot_menu_bindings(&self) -> Result<Vec<(String, i64)>> {
        let rows = sqlx::query(
            "SELECT bot_username, menu_id FROM bot_menu_bindings ORDER BY bot_username ASC",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| {
                (
                    r.try_get::<String, _>("bot_username").unwrap_or_default(),
                    r.try_get::<i64, _>("menu_id").unwrap_or_default(),
                )
            })
            .collect())
    }

    async fn set_bot_parent(
        &self,
        bot_username: &str,
        parent_bot_username: Option<&str>,
    ) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@');
        let parent = parent_bot_username
            .map(|p| p.trim().trim_start_matches('@').to_ascii_lowercase())
            .filter(|p| !p.is_empty());
        let res = sqlx::query(
            "UPDATE bot_instances SET parent_bot_username = $2, updated_at = NOW() WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(key)
        .bind(parent)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn list_system_bots(&self) -> Result<Vec<BotInstance>> {
        let rows = sqlx::query(
            "SELECT * FROM bot_instances WHERE owner_tg_uid IS NULL ORDER BY created_at ASC, LOWER(bot_username) ASC",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_bot_instance).collect())
    }

    async fn list_ranking_defs(&self) -> Result<Vec<RankingDef>> {
        let rows = sqlx::query("SELECT * FROM ranking_defs ORDER BY key")
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_ranking_def).collect())
    }

    async fn upsert_ranking_def(&self, def: &RankingDef) -> Result<RankingDef> {
        let row = sqlx::query(
            "INSERT INTO ranking_defs (key, title, metric, filter, limit_n, enabled) VALUES ($1,$2,$3,$4,$5,$6) \
             ON CONFLICT (key) DO UPDATE SET title = EXCLUDED.title, metric = EXCLUDED.metric, \
                 filter = EXCLUDED.filter, limit_n = EXCLUDED.limit_n, enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(&def.key)
        .bind(&def.title)
        .bind(&def.metric)
        .bind(&def.filter)
        .bind(def.limit_n)
        .bind(def.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_ranking_def(&row))
    }

    async fn list_ranking_entries(&self, def_key: &str) -> Result<Vec<RankingEntry>> {
        let rows = sqlx::query("SELECT * FROM ranking_entries WHERE def_key = $1 ORDER BY CASE WHEN pinned THEN 0 ELSE 1 END, CASE WHEN sort > 0 THEN sort ELSE 2147483647 END, score DESC, id")
        .bind(def_key)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_ranking_entry).collect())
    }

    async fn upsert_ranking_entry(&self, entry: &RankingEntry) -> Result<RankingEntry> {
        let row = sqlx::query("INSERT INTO ranking_entries (def_key, target, title, kind, sort, pinned, hidden, score, meta) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (def_key, target) DO UPDATE SET title = EXCLUDED.title, kind = EXCLUDED.kind, sort = EXCLUDED.sort, pinned = EXCLUDED.pinned, hidden = EXCLUDED.hidden, score = EXCLUDED.score, meta = EXCLUDED.meta, updated_at = NOW() RETURNING *")
        .bind(&entry.def_key)
        .bind(&entry.target)
        .bind(&entry.title)
        .bind(&entry.kind)
        .bind(entry.sort)
        .bind(entry.pinned)
        .bind(entry.hidden)
        .bind(entry.score)
        .bind(&entry.meta)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_ranking_entry(&row))
    }

    async fn reorder_ranking_entries(&self, def_key: &str, ids: &[i64]) -> Result<usize> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut updated = 0usize;
        for (i, id) in ids.iter().enumerate() {
            let res = sqlx::query("UPDATE ranking_entries SET sort = $1, updated_at = NOW() WHERE id = $2 AND def_key = $3")
                .bind(((i + 1) * 10) as i32)
                .bind(id)
                .bind(def_key)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            updated += res.rows_affected() as usize;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(updated)
    }

    async fn delete_ranking_entry(&self, id: i64) -> Result<bool> {
        let res = sqlx::query("DELETE FROM ranking_entries WHERE id = $1")
            .bind(id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn save_ranking_snapshot(&self, rank_key: &str, items: &serde_json::Value) -> Result<()> {
        sqlx::query(
            "INSERT INTO ranking_snapshots (rank_key, items, computed_at) VALUES ($1, $2, NOW()) \
             ON CONFLICT (rank_key) DO UPDATE SET items = EXCLUDED.items, computed_at = NOW()",
        )
        .bind(rank_key)
        .bind(items)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get_ranking_snapshot(&self, rank_key: &str) -> Result<Option<RankingSnapshot>> {
        let row = sqlx::query("SELECT * FROM ranking_snapshots WHERE rank_key = $1")
            .bind(rank_key)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_ranking_snapshot))
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

fn row_to_menu_revision(r: &sqlx::postgres::PgRow) -> MenuRevision {
    MenuRevision {
        id: r.get("id"),
        menu_id: r.get("menu_id"),
        version_no: r.get("version_no"),
        doc: r.try_get("doc").unwrap_or_else(|_| serde_json::json!({})),
        created_at: r.try_get("created_at").unwrap_or_else(|_| Utc::now()),
        updated_at: r.try_get("updated_at").unwrap_or_else(|_| Utc::now()),
        published_at: r.try_get("published_at").ok().flatten(),
        published_by: r.try_get("published_by").ok().flatten(),
        note: r.try_get("note").unwrap_or_default(),
    }
}

/// `menus` 行 → `Menu`。`published_revision_no` / `published_doc` 只有走
/// `LEFT JOIN menu_revisions` 的查询才有列（纯 `RETURNING *` 没有），用 `try_get` 兜底。
fn row_to_menu(r: &sqlx::postgres::PgRow) -> Menu {
    Menu {
        id: r.get("id"),
        brand_name: r.try_get("brand_name").unwrap_or_default(),
        official_channel: r.try_get("official_channel").unwrap_or_default(),
        menu_button: r.try_get("menu_button").unwrap_or_default(),
        draft_doc: r.try_get("draft_doc").unwrap_or_else(|_| serde_json::json!({})),
        published_revision_id: r.try_get("published_revision_id").ok().flatten(),
        published_revision_no: r.try_get("published_revision_no").ok().flatten(),
        published_doc: r.try_get("published_doc").ok().flatten(),
        created_at: r.try_get("created_at").unwrap_or_else(|_| Utc::now()),
        updated_by: r.try_get("updated_by").ok().flatten(),
        updated_at: r.try_get("updated_at").unwrap_or_else(|_| Utc::now()),
    }
}

fn row_to_ranking_def(r: &sqlx::postgres::PgRow) -> RankingDef {
    RankingDef {
        key: r.get("key"),
        title: r.get("title"),
        metric: r.get("metric"),
        filter: r.get("filter"),
        limit_n: r.get("limit_n"),
        enabled: r.get("enabled"),
    }
}

fn row_to_ranking_entry(r: &sqlx::postgres::PgRow) -> RankingEntry {
    RankingEntry {
        id: r.get("id"),
        def_key: r.get("def_key"),
        target: r.get("target"),
        title: r.get("title"),
        kind: r.get("kind"),
        sort: r.get("sort"),
        pinned: r.get("pinned"),
        hidden: r.get("hidden"),
        score: r.get("score"),
        meta: r.get("meta"),
    }
}

fn row_to_ranking_snapshot(r: &sqlx::postgres::PgRow) -> RankingSnapshot {
    RankingSnapshot {
        rank_key: r.get("rank_key"),
        computed_at: r.get("computed_at"),
        items: r.get("items"),
    }
}
