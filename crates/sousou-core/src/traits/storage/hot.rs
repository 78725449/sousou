//! `hot` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + HotStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait HotStore: Send + Sync {
    // --- Data-driven dimensions (R-15) ---
    async fn list_categories(&self, vertical: Option<&str>) -> Result<Vec<Category>>;
    /// Insert or update by unique `slug`; returns the stored row.
    async fn upsert_category(&self, category: &Category) -> Result<Category>;

    // --- 热搜管理：内容分类与关键词运营覆盖 ---
    async fn list_hot_categories(&self) -> Result<Vec<HotCategory>>;
    /// Insert or update by unique `slug`.
    async fn upsert_hot_category(&self, category: &HotCategory) -> Result<HotCategory>;
    /// 按给定 slug 顺序重排（10, 20, 30 ...），返回更新条数。
    async fn reorder_hot_categories(&self, slugs: &[String]) -> Result<usize>;
    /// 删除分类（含内置播种的分类）；关联热搜词的 category_id 置空，不留引用。
    async fn delete_hot_category(&self, slug: &str) -> Result<bool>;
    async fn list_hot_keyword_meta(&self, limit: usize) -> Result<Vec<HotKeywordMeta>>;
    async fn upsert_hot_keyword_meta(&self, meta: &HotKeywordMeta) -> Result<HotKeywordMeta>;
    /// 按给定关键词顺序重排（10, 20, 30 ...），返回更新条数。
    async fn reorder_hot_keywords(&self, keywords: &[String]) -> Result<usize>;
    async fn list_facets(&self, vertical: Option<&str>) -> Result<Vec<Facet>>;
    /// Insert or update by unique `(vertical, key, code)`.
    async fn upsert_facet(&self, facet: &Facet) -> Result<Facet>;
    async fn list_quick_filters(&self, vertical: Option<&str>) -> Result<Vec<QuickFilter>>;
    /// Insert or update by unique `(vertical, facet_key, code)`.
    async fn upsert_quick_filter(&self, filter: &QuickFilter) -> Result<QuickFilter>;

    // --- Keyword targeting (R-20) ---
    async fn find_keyword(&self, title: &str) -> Result<Option<Keyword>>;
    async fn upsert_keyword(&self, title: &str, money_cents: i64, enabled: bool) -> Result<Keyword>;
    async fn list_keywords(&self, limit: usize) -> Result<Vec<Keyword>>;
    async fn bump_keyword_search(&self, title: &str) -> Result<()>;
    async fn list_keyword_targets(&self, keyword_title: &str) -> Result<Vec<KeywordTarget>>;
    async fn upsert_keyword_target(
        &self,
        keyword_id: i64,
        peer_id: i64,
        sort: i32,
        paid_until: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<KeywordTarget>;
    async fn delete_keyword_target(&self, id: i64) -> Result<bool>;

    // --- Discovery links (P3, link-only; harvesting is a separate switch) ---
    /// Upsert a discovered link by `(keyword, source, username)`; true when newly inserted.
    async fn record_discovery_link(&self, link: &DiscoveryLink) -> Result<bool>;
    async fn list_discovery_links(&self, state: Option<&str>, limit: usize) -> Result<Vec<DiscoveryLink>>;
    /// Move up to `limit` pending links to `queued` and return them.
    async fn queue_pending_discovery_links(&self, limit: usize) -> Result<Vec<DiscoveryLink>>;
}
