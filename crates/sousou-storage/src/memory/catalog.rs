//! `catalog` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl CatalogStore for MemoryStorage {
    async fn upsert_document(&self, doc: &IndexedDocument) -> Result<()> {
        let mut d = doc.clone();
        if d.status.trim().is_empty() {
            d.status = PEER_STATUS_INDEXED.to_string();
        }
        // 与 PG 的 `ON CONFLICT (doc_id) DO UPDATE` 对齐（见 pg_redis.rs upsert_document）：
        //   tier      = CASE WHEN old.tier='F' THEN 'F' ELSE new END   ← 'F' 粘滞
        //   views     = GREATEST(old, new)
        //   forwards  = GREATEST(old, new)
        //   replies / reactions / impressions / clicks 在 DO UPDATE 的 SET 清单里没有，故保留旧值
        // 其余在 SET 清单里的列（title/body/media_codes/media_meta/entity_keys/
        // profile_version/media_fingerprint/is_nsfw/has_vector/simhash/status/
        // gate_reason/indexed_at）按新值覆盖。
        if let Some(mut existing) = self.docs.get_mut(&doc.doc_id) {
            // 旧 tier 仅在等于 'F' 时覆盖新值；否则用新 doc 的 tier（empty 也照收）。
            if existing.tier == "F" {
                d.tier = "F".to_string();
            }
            d.views = existing.views.max(d.views);
            d.forwards = existing.forwards.max(d.forwards);
            d.replies = existing.replies;
            d.reactions = existing.reactions;
            d.impressions = existing.impressions;
            d.clicks = existing.clicks;
            *existing = d;
            return Ok(());
        }
        self.docs.insert(doc.doc_id.clone(), d);
        Ok(())
    }

    async fn get_document(&self, doc_id: &str) -> Result<Option<IndexedDocument>> {
        Ok(self.docs.get(doc_id).map(|d| d.clone()))
    }

    async fn list_peer_top_documents(&self, peer_id: i64, limit: usize) -> Result<Vec<IndexedDocument>> {
        let mut items: Vec<IndexedDocument> = self
            .docs
            .iter()
            .filter(|e| e.value().peer_id == peer_id && e.value().doc_kind != DocKind::Channel && e.value().doc_kind != DocKind::Group)
            .map(|e| e.value().clone())
            .collect();
        items.sort_by(|a, b| b.views.cmp(&a.views).then_with(|| b.published_at.cmp(&a.published_at)));
        items.truncate(limit);
        Ok(items)
    }

    async fn record_click(&self, doc_id: &str, tg_user_id: Option<i64>, kind: DocKind) -> Result<()> {
        let mut adult = None;
        if let Some(mut d) = self.docs.get_mut(doc_id) {
            d.clicks += 1;
            adult = Some(d.is_nsfw || self.peers.get(&d.peer_id).is_some_and(|p| p.is_nsfw));
        }
        if let Some(uid) = tg_user_id {
            {
                let mut prefs = self.user_clicks.entry(uid).or_default();
                *prefs.entry(kind).or_insert(0) += 1;
            }
            if let Some(adult) = adult {
                self.record_adult_signal(uid, adult, if adult { 2 } else { 1 }).await?;
            }
        }
        Ok(())
    }

    async fn record_adult_signal(&self, tg_user_id: i64, adult: bool, weight: u32) -> Result<()> {
        let mut e = self.user_adult.entry(tg_user_id).or_insert((0, 0));
        if adult {
            e.0 += weight as u64;
        } else {
            e.1 += weight as u64;
        }
        if e.0 + e.1 > 200 {
            *e = (e.0 / 2, e.1 / 2);
        }
        Ok(())
    }

    async fn get_adult_affinity(&self, tg_user_id: i64) -> Result<f64> {
        let (a, c) = self.user_adult.get(&tg_user_id).map(|e| *e).unwrap_or((0, 0));
        Ok((a as f64 + 1.0) / ((a + c) as f64 + 2.0))
    }

    async fn record_impressions(&self, doc_ids: &[String]) -> Result<()> {
        for id in doc_ids {
            if let Some(mut d) = self.docs.get_mut(id) {
                d.impressions += 1;
            }
        }
        Ok(())
    }

    async fn set_document_reactions(&self, doc_id: &str, total: i32) -> Result<bool> {
        match self.docs.get_mut(doc_id) {
            Some(mut d) => {
                d.reactions = total.max(0);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn add_document_reactions(&self, doc_id: &str, delta: i32) -> Result<bool> {
        match self.docs.get_mut(doc_id) {
            Some(mut d) => {
                d.reactions = (d.reactions + delta).max(0);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn get_user_category_affinity(&self, tg_user_id: i64) -> Result<HashMap<DocKind, f64>> {
        let Some(counts) = self.user_clicks.get(&tg_user_id) else {
            return Ok(HashMap::new());
        };
        let total: u64 = counts.values().sum();
        if total == 0 {
            return Ok(HashMap::new());
        }
        Ok(counts
            .iter()
            .map(|(k, v)| (*k, *v as f64 / total as f64))
            .collect())
    }

    async fn upsert_shared_index_catalog(&self, node_id: &str, catalog: &IndexCatalog) -> Result<()> {
        self.shared_index_catalogs
            .write()
            .insert((node_id.to_string(), catalog.index_name.clone()), catalog.clone());
        Ok(())
    }

    async fn list_shared_index_splits(&self, index_name: &str) -> Result<Vec<IndexSplit>> {
        let mut out: Vec<IndexSplit> = Vec::new();
        for ((_, name), catalog) in self.shared_index_catalogs.read().iter() {
            if name != index_name {
                continue;
            }
            for split in catalog
                .active_splits
                .iter()
                .chain(catalog.active_split.iter())
            {
                if split.state.eq_ignore_ascii_case("published")
                    && !out
                        .iter()
                        .any(|s| s.split_id == split.split_id && s.node_id == split.node_id)
                {
                    out.push(split.clone());
                }
            }
        }
        out.sort_by(|a, b| a.node_id.cmp(&b.node_id).then(a.split_id.cmp(&b.split_id)));
        Ok(out)
    }

    async fn get_shared_index_catalog(
        &self,
        node_id: &str,
        index_name: &str,
    ) -> Result<Option<IndexCatalog>> {
        Ok(self
            .shared_index_catalogs
            .read()
            .get(&(node_id.to_string(), index_name.to_string()))
            .cloned())
    }

}
