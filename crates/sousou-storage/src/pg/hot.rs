//! `hot` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl HotStore for PostgresRedisStorage {
    async fn list_categories(&self, vertical: Option<&str>) -> Result<Vec<Category>> {
        let rows = sqlx::query(
            "SELECT * FROM categories WHERE ($1::text IS NULL OR vertical = $1) ORDER BY sort, id",
        )
        .bind(vertical)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_category).collect())
    }

    async fn upsert_category(&self, category: &Category) -> Result<Category> {
        let vertical = if category.vertical.is_empty() { "generic" } else { category.vertical.as_str() };
        let row = sqlx::query(
            "INSERT INTO categories (slug, name, parent_id, vertical, sort, enabled) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (slug) DO UPDATE SET name = EXCLUDED.name, parent_id = EXCLUDED.parent_id, \
                 vertical = EXCLUDED.vertical, sort = EXCLUDED.sort, enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(&category.slug)
        .bind(&category.name)
        .bind(category.parent_id)
        .bind(vertical)
        .bind(category.sort)
        .bind(category.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_category(&row))
    }

    async fn list_hot_categories(&self) -> Result<Vec<HotCategory>> {
        let rows = sqlx::query("SELECT * FROM hot_categories ORDER BY sort, id")
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_hot_category).collect())
    }

    async fn upsert_hot_category(&self, category: &HotCategory) -> Result<HotCategory> {
        let keywords = serde_json::Value::Array(
            category
                .keywords
                .iter()
                .map(|k| serde_json::Value::String(k.clone()))
                .collect(),
        );
        let row = sqlx::query("INSERT INTO hot_categories (slug, emoji, name, keywords, sort, enabled) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (slug) DO UPDATE SET emoji = EXCLUDED.emoji, name = EXCLUDED.name, keywords = EXCLUDED.keywords, sort = EXCLUDED.sort, enabled = EXCLUDED.enabled, updated_at = NOW() RETURNING *")
        .bind(&category.slug)
        .bind(&category.emoji)
        .bind(&category.name)
        .bind(keywords)
        .bind(category.sort)
        .bind(category.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_hot_category(&row))
    }

    async fn reorder_hot_categories(&self, slugs: &[String]) -> Result<usize> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut updated = 0usize;
        for (i, slug) in slugs.iter().enumerate() {
            let res = sqlx::query("UPDATE hot_categories SET sort = $1, updated_at = NOW() WHERE slug = $2")
                .bind(((i + 1) * 10) as i32)
                .bind(slug)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            updated += res.rows_affected() as usize;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(updated)
    }

    async fn delete_hot_category(&self, slug: &str) -> Result<bool> {
        // hot_keyword_meta.category_id 是 ON DELETE SET NULL，删除后不残留引用。
        let res = sqlx::query("DELETE FROM hot_categories WHERE slug = $1")
            .bind(slug)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn list_hot_keyword_meta(&self, limit: usize) -> Result<Vec<HotKeywordMeta>> {
        let rows = sqlx::query("SELECT * FROM hot_keyword_meta ORDER BY CASE WHEN sort > 0 THEN sort ELSE 2147483647 END, keyword LIMIT $1")
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_hot_keyword_meta).collect())
    }

    async fn reorder_hot_keywords(&self, keywords: &[String]) -> Result<usize> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut updated = 0usize;
        for (i, kw) in keywords.iter().enumerate() {
            let res = sqlx::query("UPDATE hot_keyword_meta SET sort = $1, updated_at = NOW() WHERE keyword = $2")
                .bind(((i + 1) * 10) as i32)
                .bind(kw.to_lowercase())
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            updated += res.rows_affected() as usize;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(updated)
    }

    async fn upsert_hot_keyword_meta(&self, meta: &HotKeywordMeta) -> Result<HotKeywordMeta> {
        let keyword = meta.keyword.to_lowercase();
        let row = sqlx::query("INSERT INTO hot_keyword_meta (keyword, category_id, enabled, sort) VALUES ($1, $2, $3, $4) ON CONFLICT (keyword) DO UPDATE SET category_id = EXCLUDED.category_id, enabled = EXCLUDED.enabled, sort = EXCLUDED.sort, updated_at = NOW() RETURNING *")
        .bind(&keyword)
        .bind(meta.category_id)
        .bind(meta.enabled)
        .bind(meta.sort)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_hot_keyword_meta(&row))
    }

    async fn list_facets(&self, vertical: Option<&str>) -> Result<Vec<Facet>> {
        let rows = sqlx::query(
            "SELECT * FROM facets WHERE ($1::text IS NULL OR vertical = $1) ORDER BY sort, id",
        )
        .bind(vertical)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_facet).collect())
    }

    async fn upsert_facet(&self, facet: &Facet) -> Result<Facet> {
        let row = sqlx::query(
            "INSERT INTO facets (vertical, key, code, label, sort, enabled) VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (vertical, key, code) DO UPDATE SET label = EXCLUDED.label, sort = EXCLUDED.sort, \
                 enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(&facet.vertical)
        .bind(&facet.key)
        .bind(&facet.code)
        .bind(&facet.label)
        .bind(facet.sort)
        .bind(facet.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_facet(&row))
    }

    async fn list_quick_filters(&self, vertical: Option<&str>) -> Result<Vec<QuickFilter>> {
        let rows = sqlx::query(
            "SELECT * FROM quick_filters WHERE ($1::text IS NULL OR vertical = $1) ORDER BY sort, id",
        )
        .bind(vertical)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_quick_filter).collect())
    }

    async fn upsert_quick_filter(&self, filter: &QuickFilter) -> Result<QuickFilter> {
        let row = sqlx::query(
            "INSERT INTO quick_filters (vertical, facet_key, code, label, sort, enabled) VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (vertical, facet_key, code) DO UPDATE SET label = EXCLUDED.label, sort = EXCLUDED.sort, \
                 enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(&filter.vertical)
        .bind(&filter.facet_key)
        .bind(&filter.code)
        .bind(&filter.label)
        .bind(filter.sort)
        .bind(filter.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_quick_filter(&row))
    }

    async fn find_keyword(&self, title: &str) -> Result<Option<Keyword>> {
        let row = sqlx::query("SELECT * FROM keywords WHERE lower(title) = lower($1) LIMIT 1")
            .bind(title.trim())
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_keyword))
    }

    async fn upsert_keyword(&self, title: &str, money_cents: i64, enabled: bool) -> Result<Keyword> {
        let row = sqlx::query(
            "INSERT INTO keywords (title, money_cents, enabled) VALUES ($1, $2, $3) \
             ON CONFLICT ((lower(title))) DO UPDATE SET money_cents = EXCLUDED.money_cents, enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(title.trim())
        .bind(money_cents)
        .bind(enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_keyword(&row))
    }

    async fn list_keywords(&self, limit: usize) -> Result<Vec<Keyword>> {
        let rows = sqlx::query("SELECT * FROM keywords ORDER BY sea DESC, id LIMIT $1")
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_keyword).collect())
    }

    async fn bump_keyword_search(&self, title: &str) -> Result<()> {
        sqlx::query("UPDATE keywords SET sea = sea + 1, updated_at = NOW() WHERE lower(title) = lower($1)")
            .bind(title.trim())
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn list_keyword_targets(&self, keyword_title: &str) -> Result<Vec<KeywordTarget>> {
        let rows = sqlx::query(
            "SELECT t.* FROM keyword_targets t JOIN keywords k ON k.id = t.keyword_id \
             WHERE lower(k.title) = lower($1) \
             ORDER BY (t.paid_until IS NOT NULL AND t.paid_until > NOW()) DESC, t.sort DESC, t.id",
        )
        .bind(keyword_title.trim())
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_keyword_target).collect())
    }

    async fn upsert_keyword_target(
        &self,
        keyword_id: i64,
        peer_id: i64,
        sort: i32,
        paid_until: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<KeywordTarget> {
        let row = sqlx::query(
            "INSERT INTO keyword_targets (keyword_id, peer_id, sort, paid_until) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (keyword_id, peer_id) DO UPDATE SET sort = EXCLUDED.sort, paid_until = EXCLUDED.paid_until, updated_at = NOW() \
             RETURNING *",
        )
        .bind(keyword_id)
        .bind(peer_id)
        .bind(sort)
        .bind(paid_until)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_keyword_target(&row))
    }

    async fn delete_keyword_target(&self, id: i64) -> Result<bool> {
        let res = sqlx::query("DELETE FROM keyword_targets WHERE id = $1")
            .bind(id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn record_discovery_link(&self, link: &DiscoveryLink) -> Result<bool> {
        let inserted = sqlx::query(
            "INSERT INTO discovery_links (keyword, source, provider, username, title, member_count, kind) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (keyword, source, username) DO NOTHING",
        )
        .bind(&link.keyword)
        .bind(link.source.code())
        .bind(&link.provider)
        .bind(&link.username)
        .bind(&link.title)
        .bind(link.member_count)
        .bind(if link.kind.is_empty() { "channel" } else { link.kind.as_str() })
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        if inserted.rows_affected() > 0 {
            return Ok(true);
        }
        sqlx::query(
            "UPDATE discovery_links SET provider = $3, title = $5, member_count = $6, kind = $7, discovered_at = NOW(), updated_at = NOW() \
             WHERE keyword = $1 AND source = $2 AND username = $4",
        )
        .bind(&link.keyword)
        .bind(link.source.code())
        .bind(&link.provider)
        .bind(&link.username)
        .bind(&link.title)
        .bind(link.member_count)
        .bind(if link.kind.is_empty() { "channel" } else { link.kind.as_str() })
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(false)
    }

    async fn list_discovery_links(&self, state: Option<&str>, limit: usize) -> Result<Vec<DiscoveryLink>> {
        let rows = sqlx::query(
            "SELECT * FROM discovery_links WHERE ($1::text IS NULL OR harvest_state = $1) \
             ORDER BY id DESC LIMIT $2",
        )
        .bind(state)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_discovery_link).collect())
    }

    async fn queue_pending_discovery_links(&self, limit: usize) -> Result<Vec<DiscoveryLink>> {
        let rows = sqlx::query(
            "UPDATE discovery_links SET harvest_state = 'queued', updated_at = NOW() \
             WHERE id IN (SELECT id FROM discovery_links WHERE harvest_state = 'pending' ORDER BY id LIMIT $1) \
             RETURNING *",
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_discovery_link).collect())
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

/// `VERTICAL_PROFILE@1` written on every indexed document (R-14). Storage has no
/// algo dependency, so the env var (the same source `AppConfig` reads) is the bridge.
fn row_to_category(r: &sqlx::postgres::PgRow) -> Category {
    Category {
        id: r.get("id"),
        slug: r.get("slug"),
        name: r.get("name"),
        parent_id: r.get("parent_id"),
        vertical: r.get("vertical"),
        sort: r.get("sort"),
        enabled: r.get("enabled"),
    }
}

fn row_to_hot_category(r: &sqlx::postgres::PgRow) -> HotCategory {
    let keywords: serde_json::Value = r.get("keywords");
    HotCategory {
        id: r.get("id"),
        slug: r.get("slug"),
        emoji: r.get("emoji"),
        name: r.get("name"),
        keywords: keywords
            .as_array()
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default(),
        sort: r.get("sort"),
        enabled: r.get("enabled"),
    }
}

fn row_to_hot_keyword_meta(r: &sqlx::postgres::PgRow) -> HotKeywordMeta {
    HotKeywordMeta {
        keyword: r.get("keyword"),
        category_id: r.get("category_id"),
        enabled: r.get("enabled"),
        sort: r.get("sort"),
    }
}

fn row_to_facet(r: &sqlx::postgres::PgRow) -> Facet {
    Facet {
        id: r.get("id"),
        vertical: r.get("vertical"),
        key: r.get("key"),
        code: r.get("code"),
        label: r.get("label"),
        sort: r.get("sort"),
        enabled: r.get("enabled"),
    }
}

fn row_to_quick_filter(r: &sqlx::postgres::PgRow) -> QuickFilter {
    QuickFilter {
        id: r.get("id"),
        vertical: r.get("vertical"),
        facet_key: r.get("facet_key"),
        code: r.get("code"),
        label: r.get("label"),
        sort: r.get("sort"),
        enabled: r.get("enabled"),
    }
}

fn row_to_keyword(r: &sqlx::postgres::PgRow) -> Keyword {
    Keyword {
        id: r.get("id"),
        title: r.get("title"),
        money_cents: r.get("money_cents"),
        sea: r.get("sea"),
        enabled: r.get("enabled"),
    }
}

fn row_to_keyword_target(r: &sqlx::postgres::PgRow) -> KeywordTarget {
    KeywordTarget {
        id: r.get("id"),
        keyword_id: r.get("keyword_id"),
        peer_id: r.get("peer_id"),
        sort: r.get("sort"),
        paid_until: r.get("paid_until"),
    }
}

fn row_to_discovery_link(r: &sqlx::postgres::PgRow) -> DiscoveryLink {
    DiscoveryLink {
        id: r.get("id"),
        keyword: r.get("keyword"),
        source: CrawlSource::from_code(&r.get::<String, _>("source")),
        provider: r.try_get("provider").unwrap_or_default(),
        username: r.get("username"),
        title: r.get("title"),
        member_count: r.get("member_count"),
        kind: r.get("kind"),
        harvest_state: r.get("harvest_state"),
        discovered_at: r.get("discovered_at"),
    }
}
