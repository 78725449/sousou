//! 本地索引目录（`LocalIndexCatalog`）：内存索引表清单与元信息。

use chrono::Utc;
use parking_lot::Mutex;
use sousou_core::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// 本地单节点 IndexCatalog adapter：把 Tantivy 的每次 commit 登记为不可变 split 世代。
///
/// 第一节点只有一个本地索引目录；catalog.json 与索引同目录，便于备份/重建。
/// 未来多节点/对象存储只需替换本 adapter（uri/leaf 路由），不改变 `IndexSplit` 契约。
pub struct LocalIndexCatalog {
    index_name: String,
    doc_mapping_version: u32,
    uri: String,
    catalog_path: Option<PathBuf>,
    state: Mutex<IndexCatalog>,
    /// 本地 catalog.json 持久化失败次数 / 最近错误（B01 可观测；下一次变更会重试写）。
    persist_failures: AtomicU64,
    last_persist_error: Mutex<Option<String>>,
    /// B12：物理 shard 名；None = 单目录兼容模式。
    shard_id: Option<String>,
}

impl LocalIndexCatalog {
    pub fn open(index_name: &str, doc_mapping_version: u32, dir_path: Option<&str>) -> Self {
        Self::open_for_shard(index_name, doc_mapping_version, dir_path, None)
    }

    /// B12：打开物理 shard 的独立 catalog（split_id 带 shard 前缀，避免同节点世代冲突）。
    pub fn open_for_shard(
        index_name: &str,
        doc_mapping_version: u32,
        dir_path: Option<&str>,
        shard_id: Option<&str>,
    ) -> Self {
        let (uri, catalog_path) = match dir_path {
            Some(dir) => (dir.to_string(), Some(PathBuf::from(dir).join("catalog.json"))),
            None => (format!("ram://{index_name}"), None),
        };
        let existing = catalog_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<IndexCatalog>(&s).ok())
            .filter(|c| c.index_name == index_name && c.doc_mapping_version == doc_mapping_version);
        let state = existing.unwrap_or_else(|| IndexCatalog {
            index_name: index_name.to_string(),
            doc_mapping_version,
            active_split: None,
            active_splits: Vec::new(),
            history: Vec::new(),
            updated_at: Utc::now(),
            pending_deletes: Vec::new(),
        });
        Self {
            index_name: index_name.to_string(),
            doc_mapping_version,
            uri,
            catalog_path,
            state: Mutex::new(state),
            persist_failures: AtomicU64::new(0),
            last_persist_error: Mutex::new(None),
            shard_id: shard_id.map(str::to_string),
        }
    }

    /// 一次 commit 完成 → 发布一个新世代 split，旧 active 进入 history（保留最近 20 个）。
    pub fn record_commit(&self, doc_count: u64) -> IndexCatalog {
        self.record_commit_with(doc_count, None, Vec::new())
    }

    /// 带 SplitMetadata 的发布（P0-1）：time_range / tags 供查询前剪枝；node_id / mapping_uid 供多节点路由。
    pub fn record_commit_with(
        &self,
        doc_count: u64,
        time_range: Option<(u64, u64)>,
        tags: Vec<String>,
    ) -> IndexCatalog {
        self.record_commit_with_pending(doc_count, time_range, tags, None)
    }

    /// 带待删除集合覆盖的发布：物理清理宽限期到期的文档时，在同一次发布中更新 pending 列表。
    pub fn record_commit_with_pending(
        &self,
        doc_count: u64,
        time_range: Option<(u64, u64)>,
        tags: Vec<String>,
        pending_deletes: Option<Vec<PendingIndexDelete>>,
    ) -> IndexCatalog {
        let mut cat = self.state.lock();
        if let Some(pending) = pending_deletes {
            cat.pending_deletes = pending;
        }
        let generation = cat.active_split.as_ref().map(|s| s.generation).unwrap_or(0) + 1;
        let node_id = Some(sousou_core::collector_node_id());
        // SplitMetadata 是「当前单目录索引」的累计摘要：标签取并集、时间取包络。
        // 删除是软隐藏/延迟物理清理，保留保守超集只会少剪、不会漏召回。
        let mut merged_tags: std::collections::BTreeSet<String> = cat
            .active_split
            .as_ref()
            .map(|s| s.tags.iter().cloned().collect())
            .unwrap_or_default();
        merged_tags.extend(tags.into_iter());
        let merged_time = match (cat.active_split.as_ref().and_then(|s| s.time_range), time_range) {
            (Some((a_from, a_to)), Some((b_from, b_to))) => {
                Some((a_from.min(b_from), a_to.max(b_to)))
            }
            (Some(existing), None) => Some(existing),
            (None, Some(batch)) => Some(batch),
            (None, None) => None,
        };
        let split = IndexSplit {
            split_id: match &self.shard_id {
                Some(shard) => format!("{}:{}:{:08}", self.index_name, shard, generation),
                None => format!("{}:{:08}", self.index_name, generation),
            },
            index_name: self.index_name.clone(),
            doc_mapping_version: self.doc_mapping_version,
            uri: self.uri.clone(),
            state: "published".to_string(),
            generation,
            doc_count,
            created_at: Utc::now(),
            time_range: merged_time,
            tags: merged_tags.into_iter().collect(),
            maturity: "published".to_string(),
            source_id: None,
            node_id,
            shard_id: self.shard_id.clone(),
            delete_opstamp: Some(generation),
            num_merge_ops: 0,
            doc_mapping_uid: format!("{}:v{}", self.index_name, self.doc_mapping_version),
        };
        if let Some(mut prev) = cat.active_split.take() {
            prev.state = "retired".to_string();
            cat.history.push(prev);
            let cap = sousou_core::DEFAULT_CATALOG_HISTORY_LIMIT;
            if cat.history.len() > cap {
                let drain = cat.history.len() - cap;
                cat.history.drain(0..drain);
            }
        }
        cat.active_split = Some(split);
        cat.updated_at = Utc::now();
        let snapshot = cat.clone();
        drop(cat);
        self.persist(&snapshot);
        snapshot
    }

    /// 记录宽限期内的隐藏删除（按 doc_id 去重并保留最早隐藏时间）。
    pub fn queue_deletes(&self, deletes: Vec<PendingIndexDelete>) -> IndexCatalog {
        if deletes.is_empty() {
            return self.snapshot();
        }
        let mut cat = self.state.lock();
        for delete in deletes {
            if let Some(existing) = cat
                .pending_deletes
                .iter_mut()
                .find(|p| p.doc_id == delete.doc_id)
            {
                *existing = delete;
            } else {
                cat.pending_deletes.push(delete);
            }
        }
        cat.updated_at = Utc::now();
        let snapshot = cat.clone();
        drop(cat);
        self.persist(&snapshot);
        snapshot
    }

    pub fn clear_pending_deletes(&self, doc_ids: &[String]) -> IndexCatalog {
        if doc_ids.is_empty() {
            return self.snapshot();
        }
        let mut cat = self.state.lock();
        let removed = cat
            .pending_deletes
            .iter()
            .filter(|p| doc_ids.iter().any(|id| id == &p.doc_id))
            .count();
        if removed == 0 {
            return cat.clone();
        }
        cat.pending_deletes
            .retain(|p| !doc_ids.iter().any(|id| id == &p.doc_id));
        cat.updated_at = Utc::now();
        let snapshot = cat.clone();
        drop(cat);
        self.persist(&snapshot);
        snapshot
    }

    /// B11：按留存策略裁剪 catalog 历史（只保留最近 max_history 个 retired split）。
    pub fn prune_history(&self, max_history: usize) -> usize {
        let mut cat = self.state.lock();
        if cat.history.len() <= max_history {
            return 0;
        }
        let drop_count = cat.history.len() - max_history;
        cat.history.drain(0..drop_count);
        cat.updated_at = Utc::now();
        let snapshot = cat.clone();
        drop(cat);
        self.persist(&snapshot);
        drop_count
    }
    pub fn snapshot(&self) -> IndexCatalog {
        self.state.lock().clone()
    }

    /// 本地 catalog.json 写失败次数（共享 catalog 仍在内存/远端更新；下次变更重试写本地）。
    pub fn persist_failures(&self) -> u64 {
        self.persist_failures.load(Ordering::Relaxed)
    }

    pub fn last_persist_error(&self) -> Option<String> {
        self.last_persist_error.lock().clone()
    }

    fn persist(&self, cat: &IndexCatalog) {
        let Some(path) = &self.catalog_path else { return };
        let tmp = path.with_extension("json.tmp");
        match serde_json::to_string_pretty(cat)
            .map_err(|e| e.to_string())
            .and_then(|json| std::fs::write(&tmp, json).map_err(|e| e.to_string()))
            .and_then(|_| std::fs::rename(&tmp, path).map_err(|e| e.to_string()))
        {
            Ok(()) => {
                *self.last_persist_error.lock() = None;
            }
            Err(e) => {
                let msg = format!("index catalog persist failed at {}: {e}", path.display());
                tracing::error!("{msg}");
                self.persist_failures.fetch_add(1, Ordering::Relaxed);
                *self.last_persist_error.lock() = Some(msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "sousou_catalog_{tag}_{}_{nonce}",
            std::process::id()
        ))
    }

    #[test]
    fn commit_metadata_accumulates_as_conservative_split_summary() {
        let dir = temp_dir("meta");
        std::fs::create_dir_all(&dir).unwrap();
        let cat = LocalIndexCatalog::open(
            LEXICAL_INDEX_NAME,
            LEXICAL_MAPPING_VERSION,
            Some(&dir.to_string_lossy()),
        );
        let first = cat.record_commit_with(1, Some((10, 20)), vec!["post".into()]);
        let active = first.active_split.as_ref().unwrap();
        assert_eq!(active.generation, 1);
        assert_eq!(active.time_range, Some((10, 20)));
        assert_eq!(active.tags, vec!["post".to_string()]);
        assert_eq!(active.node_id, Some(sousou_core::collector_node_id()));
        assert_eq!(
            active.doc_mapping_uid,
            format!("{LEXICAL_INDEX_NAME}:v{LEXICAL_MAPPING_VERSION}")
        );
        assert_eq!(active.delete_opstamp, Some(1));

        let second = cat.record_commit_with(2, Some((30, 40)), vec!["video".into()]);
        let active = second.active_split.as_ref().unwrap();
        assert_eq!(active.generation, 2);
        assert_eq!(active.time_range, Some((10, 40)), "envelope keeps old rows recallable");
        assert_eq!(
            active.tags,
            vec!["post".to_string(), "video".to_string()],
            "tags are unioned so pruning never drops old docs"
        );
        assert_eq!(second.history.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persist_failures_are_observable_and_next_commit_retries() {
        let dir = temp_dir("persist");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_string_lossy().to_string();
        let cat = LocalIndexCatalog::open(
            LEXICAL_INDEX_NAME,
            LEXICAL_MAPPING_VERSION,
            Some(&path),
        );
        cat.record_commit_with(1, Some((10, 20)), vec!["post".into()]);
        assert_eq!(cat.persist_failures(), 0);
        assert!(cat.last_persist_error().is_none());

        // 把目标目录替换成同名文件，模拟磁盘/权限故障；内存 catalog 仍推进，错误必须可见。
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(&dir, b"not a directory").unwrap();
        let failed = cat.record_commit_with(2, Some((30, 40)), vec!["video".into()]);
        assert_eq!(failed.active_split.as_ref().unwrap().generation, 2);
        assert_eq!(cat.persist_failures(), 1);
        assert!(cat.last_persist_error().is_some());

        // 故障恢复后下一次变更自动重试写成功，并清空最近错误（失败计数保留）。
        std::fs::remove_file(&dir).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let recovered = cat.record_commit_with(3, None, Vec::new());
        assert_eq!(recovered.active_split.as_ref().unwrap().generation, 3);
        assert_eq!(cat.persist_failures(), 1);
        assert!(cat.last_persist_error().is_none());
        assert!(dir.join("catalog.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn prune_history_keeps_newest_and_persists() {
        let dir = temp_dir("prune");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_string_lossy().to_string();
        let cat = LocalIndexCatalog::open(LEXICAL_INDEX_NAME, LEXICAL_MAPPING_VERSION, Some(&path));
        for i in 0..5u64 {
            cat.record_commit_with(i, None, Vec::new());
        }
        assert_eq!(cat.snapshot().history.len(), 4);
        assert_eq!(cat.prune_history(2), 2);
        assert_eq!(cat.snapshot().history.len(), 2);
        let reopened = LocalIndexCatalog::open(LEXICAL_INDEX_NAME, LEXICAL_MAPPING_VERSION, Some(&path));
        assert_eq!(
            reopened.snapshot().history.len(),
            2,
            "prune must persist catalog.json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
