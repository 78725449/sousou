//! `hot` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl HotStore for MemoryStorage {
    async fn list_categories(&self, vertical: Option<&str>) -> Result<Vec<Category>> {
        let mut rows: Vec<Category> = self
            .categories
            .read()
            .iter()
            .filter(|c| vertical.is_none_or(|v| c.vertical == v))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
        Ok(rows)
    }

    async fn list_hot_categories(&self) -> Result<Vec<HotCategory>> {
        let mut rows = self.hot_categories.read().clone();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
        Ok(rows)
    }

    async fn upsert_hot_category(&self, category: &HotCategory) -> Result<HotCategory> {
        let mut rows = self.hot_categories.write();
        if let Some(existing) = rows.iter_mut().find(|c| c.slug == category.slug) {
            existing.emoji = category.emoji.clone();
            existing.name = category.name.clone();
            existing.keywords = category.keywords.clone();
            existing.sort = category.sort;
            existing.enabled = category.enabled;
            return Ok(existing.clone());
        }
        let row = HotCategory {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            slug: category.slug.clone(),
            emoji: category.emoji.clone(),
            name: category.name.clone(),
            keywords: category.keywords.clone(),
            sort: category.sort,
            enabled: category.enabled,
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn reorder_hot_categories(&self, slugs: &[String]) -> Result<usize> {
        // 先在副本上算完新 sort，再整体替换：与 PG 的事务语义一致（不留半改状态）。
        let mut rows = self.hot_categories.write();
        let mut next: Vec<HotCategory> = rows.clone();
        let mut updated = 0usize;
        for (i, slug) in slugs.iter().enumerate() {
            if let Some(row) = next.iter_mut().find(|c| &c.slug == slug) {
                row.sort = ((i + 1) * 10) as i32;
                updated += 1;
            }
        }
        *rows = next;
        Ok(updated)
    }

    async fn delete_hot_category(&self, slug: &str) -> Result<bool> {
        let mut rows = self.hot_categories.write();
        let Some(id) = rows.iter().find(|c| c.slug == slug).map(|c| c.id) else {
            return Ok(false);
        };
        rows.retain(|c| c.slug != slug);
        let mut meta = self.hot_keyword_meta.write();
        for m in meta.values_mut() {
            if m.category_id == Some(id) {
                m.category_id = None;
            }
        }
        Ok(true)
    }

    async fn list_hot_keyword_meta(&self, limit: usize) -> Result<Vec<HotKeywordMeta>> {
        let mut rows: Vec<HotKeywordMeta> =
            self.hot_keyword_meta.read().values().cloned().collect();
        rows.sort_by(|a, b| {
            let ka = if a.sort > 0 { a.sort } else { i32::MAX };
            let kb = if b.sort > 0 { b.sort } else { i32::MAX };
            ka.cmp(&kb).then(a.keyword.cmp(&b.keyword))
        });
        rows.truncate(limit);
        Ok(rows)
    }

    async fn reorder_hot_keywords(&self, keywords: &[String]) -> Result<usize> {
        // 先在副本上算完新 sort，再整体替换：与 PG 的事务语义一致（不留半改状态）。
        let mut rows = self.hot_keyword_meta.write();
        let mut next: HashMap<String, HotKeywordMeta> = rows.clone();
        let mut updated = 0usize;
        for (i, kw) in keywords.iter().enumerate() {
            let key = kw.to_lowercase();
            if let Some(row) = next.get_mut(&key) {
                row.sort = ((i + 1) * 10) as i32;
                updated += 1;
            }
        }
        *rows = next;
        Ok(updated)
    }

    async fn upsert_hot_keyword_meta(&self, meta: &HotKeywordMeta) -> Result<HotKeywordMeta> {
        let key = meta.keyword.to_lowercase();
        let mut row = meta.clone();
        row.keyword = key.clone();
        self.hot_keyword_meta.write().insert(key, row.clone());
        Ok(row)
    }

    async fn upsert_category(&self, category: &Category) -> Result<Category> {
        let vertical = if category.vertical.is_empty() { "generic".to_string() } else { category.vertical.clone() };
        let mut rows = self.categories.write();
        if let Some(existing) = rows.iter_mut().find(|c| c.slug == category.slug) {
            existing.name = category.name.clone();
            existing.parent_id = category.parent_id;
            existing.vertical = vertical;
            existing.sort = category.sort;
            existing.enabled = category.enabled;
            return Ok(existing.clone());
        }
        let row = Category {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            slug: category.slug.clone(),
            name: category.name.clone(),
            parent_id: category.parent_id,
            vertical,
            sort: category.sort,
            enabled: category.enabled,
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn list_facets(&self, vertical: Option<&str>) -> Result<Vec<Facet>> {
        let mut rows: Vec<Facet> = self
            .facets
            .read()
            .iter()
            .filter(|f| vertical.is_none_or(|v| f.vertical == v))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
        Ok(rows)
    }

    async fn upsert_facet(&self, facet: &Facet) -> Result<Facet> {
        let mut rows = self.facets.write();
        if let Some(existing) = rows
            .iter_mut()
            .find(|f| f.vertical == facet.vertical && f.key == facet.key && f.code == facet.code)
        {
            existing.label = facet.label.clone();
            existing.sort = facet.sort;
            existing.enabled = facet.enabled;
            return Ok(existing.clone());
        }
        let row = Facet { id: self.next_id.fetch_add(1, Ordering::Relaxed), ..facet.clone() };
        rows.push(row.clone());
        Ok(row)
    }

    async fn list_quick_filters(&self, vertical: Option<&str>) -> Result<Vec<QuickFilter>> {
        let mut rows: Vec<QuickFilter> = self
            .quick_filters
            .read()
            .iter()
            .filter(|f| vertical.is_none_or(|v| f.vertical == v))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
        Ok(rows)
    }

    async fn upsert_quick_filter(&self, filter: &QuickFilter) -> Result<QuickFilter> {
        let mut rows = self.quick_filters.write();
        if let Some(existing) = rows
            .iter_mut()
            .find(|f| f.vertical == filter.vertical && f.facet_key == filter.facet_key && f.code == filter.code)
        {
            existing.label = filter.label.clone();
            existing.sort = filter.sort;
            existing.enabled = filter.enabled;
            return Ok(existing.clone());
        }
        let row = QuickFilter { id: self.next_id.fetch_add(1, Ordering::Relaxed), ..filter.clone() };
        rows.push(row.clone());
        Ok(row)
    }

    async fn find_keyword(&self, title: &str) -> Result<Option<Keyword>> {
        let needle = title.trim().to_lowercase();
        Ok(self
            .keywords
            .read()
            .iter()
            .find(|k| k.title.trim().to_lowercase() == needle)
            .cloned())
    }

    async fn upsert_keyword(&self, title: &str, money_cents: i64, enabled: bool) -> Result<Keyword> {
        let title = title.trim();
        let mut rows = self.keywords.write();
        if let Some(existing) = rows.iter_mut().find(|k| k.title.eq_ignore_ascii_case(title)) {
            existing.money_cents = money_cents;
            existing.enabled = enabled;
            return Ok(existing.clone());
        }
        let row = Keyword {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            title: title.to_string(),
            money_cents,
            sea: 0,
            enabled,
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn list_keywords(&self, limit: usize) -> Result<Vec<Keyword>> {
        let mut rows: Vec<Keyword> = self.keywords.read().clone();
        rows.sort_by(|a, b| b.sea.cmp(&a.sea).then(a.id.cmp(&b.id)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn bump_keyword_search(&self, title: &str) -> Result<()> {
        let needle = title.trim().to_lowercase();
        if let Some(k) = self
            .keywords
            .write()
            .iter_mut()
            .find(|k| k.title.trim().to_lowercase() == needle)
        {
            k.sea += 1;
        }
        Ok(())
    }

    async fn list_keyword_targets(&self, keyword_title: &str) -> Result<Vec<KeywordTarget>> {
        let needle = keyword_title.trim().to_lowercase();
        let Some(kw) = self
            .keywords
            .read()
            .iter()
            .find(|k| k.title.trim().to_lowercase() == needle)
            .cloned()
        else {
            return Ok(Vec::new());
        };
        let now = Utc::now();
        let mut rows: Vec<KeywordTarget> = self
            .keyword_targets
            .read()
            .iter()
            .filter(|t| t.keyword_id == kw.id)
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let pa = a.paid_until.is_some_and(|u| u > now);
            let pb = b.paid_until.is_some_and(|u| u > now);
            pb.cmp(&pa).then(b.sort.cmp(&a.sort)).then(a.id.cmp(&b.id))
        });
        Ok(rows)
    }

    async fn upsert_keyword_target(
        &self,
        keyword_id: i64,
        peer_id: i64,
        sort: i32,
        paid_until: Option<chrono::DateTime<Utc>>,
    ) -> Result<KeywordTarget> {
        let mut rows = self.keyword_targets.write();
        if let Some(existing) = rows.iter_mut().find(|t| t.keyword_id == keyword_id && t.peer_id == peer_id) {
            existing.sort = sort;
            existing.paid_until = paid_until;
            return Ok(existing.clone());
        }
        let row = KeywordTarget {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            keyword_id,
            peer_id,
            sort,
            paid_until,
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn delete_keyword_target(&self, id: i64) -> Result<bool> {
        let mut rows = self.keyword_targets.write();
        let before = rows.len();
        rows.retain(|t| t.id != id);
        Ok(rows.len() != before)
    }

    async fn record_discovery_link(&self, link: &DiscoveryLink) -> Result<bool> {
        let mut rows = self.discovery_links.write();
        if let Some(existing) = rows.iter_mut().find(|l| {
            let same_username = if link.username.starts_with('+') {
                // 邀请 hash 区分大小写（与 PG 唯一键语义一致）。
                l.username == link.username
            } else {
                l.username.eq_ignore_ascii_case(&link.username)
            };
            l.keyword == link.keyword && l.source == link.source && same_username
        }) {
            existing.title = link.title.clone();
            existing.provider = link.provider.clone();
            existing.member_count = link.member_count;
            existing.kind = link.kind.clone();
            existing.discovered_at = Some(Utc::now());
            return Ok(false);
        }
        let mut row = link.clone();
        row.id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if row.harvest_state.is_empty() {
            row.harvest_state = "pending".to_string();
        }
        row.discovered_at = Some(Utc::now());
        rows.push(row);
        Ok(true)
    }

    async fn list_discovery_links(&self, state: Option<&str>, limit: usize) -> Result<Vec<DiscoveryLink>> {
        let mut rows: Vec<DiscoveryLink> = self
            .discovery_links
            .read()
            .iter()
            .filter(|l| state.is_none_or(|s| l.harvest_state == s))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn queue_pending_discovery_links(&self, limit: usize) -> Result<Vec<DiscoveryLink>> {
        let mut rows = self.discovery_links.write();
        let mut out = Vec::new();
        for link in rows.iter_mut() {
            if link.harvest_state == "pending" && out.len() < limit {
                link.harvest_state = "queued".to_string();
                out.push(link.clone());
            }
        }
        Ok(out)
    }

}
