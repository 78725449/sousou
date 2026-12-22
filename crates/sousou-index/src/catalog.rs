use chrono::Utc;
use parking_lot::Mutex;
use sousou_core::*;
use std::path::PathBuf;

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
}

impl LocalIndexCatalog {
    pub fn open(index_name: &str, doc_mapping_version: u32, dir_path: Option<&str>) -> Self {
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
        let node_id = std::env::var("COLLECTOR_NODE_ID")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .or_else(|| Some("node-0".to_string()));
        let split = IndexSplit {
            split_id: format!("{}:{:08}", self.index_name, generation),
            index_name: self.index_name.clone(),
            doc_mapping_version: self.doc_mapping_version,
            uri: self.uri.clone(),
            state: "published".to_string(),
            generation,
            doc_count,
            created_at: Utc::now(),
            time_range,
            tags,
            maturity: "published".to_string(),
            source_id: None,
            node_id,
            delete_opstamp: Some(generation),
            num_merge_ops: 0,
            doc_mapping_uid: format!("{}:v{}", self.index_name, self.doc_mapping_version),
        };
        if let Some(mut prev) = cat.active_split.take() {
            prev.state = "retired".to_string();
            cat.history.push(prev);
            if cat.history.len() > 20 {
                let drain = cat.history.len() - 20;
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

    pub fn snapshot(&self) -> IndexCatalog {
        self.state.lock().clone()
    }

    fn persist(&self, cat: &IndexCatalog) {
        let Some(path) = &self.catalog_path else { return };
        let tmp = path.with_extension("json.tmp");
        match serde_json::to_string_pretty(cat)
            .map_err(|e| e.to_string())
            .and_then(|json| std::fs::write(&tmp, json).map_err(|e| e.to_string()))
            .and_then(|_| std::fs::rename(&tmp, path).map_err(|e| e.to_string()))
        {
            Ok(()) => {}
            Err(e) => eprintln!("index catalog persist failed at {}: {e}", path.display()),
        }
    }
}
