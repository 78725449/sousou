//! RI-03：采集侧增量同步编排（覆盖层 + 回填后变更回放）。
//!
//! 纯逻辑在 `sousou_core::incremental_sync`；这里只负责读取存储缓冲并在统一的
//! `SearchEngine::publish_documents_with_checkpoint` 发布口套用，不新建第二条入库链。

use sousou_core::*;
use sousou_index::SearchEngine;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SyncReplaySummary {
    pub applied: usize,
    pub deletes: usize,
    pub edits: usize,
}

/// 在回填批次发布前套用未应用变更与历史删除墓碑；返回被覆盖的文档数。
pub async fn apply_pending_overlay(
    storage: &dyn StorageRepository,
    subject_key: &str,
    docs: &mut [IndexedDocument],
) -> Result<usize> {
    if docs.is_empty() {
        return Ok(0);
    }
    let pending = storage
        .list_pending_crawl_sync_changes(subject_key, 1000)
        .await?;
    let tombstones = storage.list_crawl_sync_deletions(subject_key).await?;
    let overlay = build_sync_overlay(&pending, &tombstones)?;
    Ok(apply_sync_overlay(docs, &overlay))
}

/// 发布完成后按 id 顺序回放主体的删除/编辑缓冲；删除墓碑永久优先于编辑与旧回填。
pub async fn replay_subject_changes(
    engine: &SearchEngine,
    subject_key: &str,
    owner_node: &str,
    lease: Option<&TaskLease>,
) -> Result<SyncReplaySummary> {
    let mut summary = SyncReplaySummary::default();
    for _ in 0..8 {
        let pending = engine
            .storage
            .list_pending_crawl_sync_changes(subject_key, 500)
            .await?;
        if pending.is_empty() {
            break;
        }
        let tombstones = engine
            .storage
            .list_crawl_sync_deletions(subject_key)
            .await?;
        let deleted: HashSet<&str> = tombstones.iter().map(|c| c.doc_id.as_str()).collect();
        let mut docs_to_publish: HashMap<String, IndexedDocument> = HashMap::new();
        let mut applied_ids: Vec<i64> = Vec::with_capacity(pending.len());

        for change in &pending {
            match change.kind {
                CrawlSyncChangeKind::Delete => {
                    summary.deletes += 1;
                    if let Some(mut doc) = engine.storage.get_document(&change.doc_id).await? {
                        if doc.status != PEER_STATUS_HIDDEN
                            || doc.gate_reason != SOURCE_DELETED_GATE_REASON
                        {
                            doc.status = PEER_STATUS_HIDDEN.to_string();
                            doc.gate_reason = SOURCE_DELETED_GATE_REASON.to_string();
                            docs_to_publish.insert(doc.doc_id.clone(), doc);
                        }
                    }
                }
                CrawlSyncChangeKind::Edit => {
                    summary.edits += 1;
                    if deleted.contains(change.doc_id.as_str()) {
                        // 删除优先：不允许编辑把已删除/待删除内容复活。
                    } else {
                        let Some(payload) = &change.payload else {
                            return Err(SousouError::Config(format!(
                                "sync edit change {} ({}) is missing payload",
                                change.id, change.doc_id
                            )));
                        };
                        let doc: IndexedDocument = serde_json::from_value(payload.clone()).map_err(|e| {
                            SousouError::Config(format!(
                                "sync edit change {} ({}) payload invalid: {e}",
                                change.id, change.doc_id
                            ))
                        })?;
                        if doc.doc_id != change.doc_id {
                            return Err(SousouError::Config(format!(
                                "sync edit change {} doc_id mismatch: {} != {}",
                                change.id, doc.doc_id, change.doc_id
                            )));
                        }
                        let prior_deleted = engine
                            .storage
                            .get_document(&doc.doc_id)
                            .await?
                            .is_some_and(|prior| {
                                prior.status == PEER_STATUS_HIDDEN
                                    && prior.gate_reason == SOURCE_DELETED_GATE_REASON
                            });
                        if !prior_deleted {
                            docs_to_publish.insert(doc.doc_id.clone(), doc);
                        }
                    }
                }
            }
            applied_ids.push(change.id);
        }

        if !docs_to_publish.is_empty() {
            let docs: Vec<IndexedDocument> = docs_to_publish.into_values().collect();
            engine
                .publish_documents_with_checkpoint(docs, None, owner_node, lease)
                .await?;
        }
        let marked = engine
            .storage
            .mark_crawl_sync_changes_applied(subject_key, &applied_ids)
            .await?;
        summary.applied += marked;
        if marked == 0 {
            break;
        }
    }
    Ok(summary)
}

/// 便捷入口：把一次源侧删除事件写入缓冲（由未来的 MTProto/update 适配器或测试调用）。
pub async fn buffer_subject_delete(
    storage: &dyn StorageRepository,
    subject_key: &str,
    doc_id: &str,
    message_id: Option<i64>,
    dedupe_key: &str,
) -> Result<CrawlSyncChange> {
    let change = CrawlSyncChange::delete(subject_key, doc_id, message_id, dedupe_key);
    storage.append_crawl_sync_change(&change).await
}

/// 把一次有界回填的输出并入首屏输出：按 doc_id 去重，保留首屏 peer/最新水位。
pub fn merge_backfill_output(target: &mut crate::web_mirror::WebMirrorCrawlOutput, backfill: crate::web_mirror::WebMirrorCrawlOutput) {
    let mut seen: HashSet<String> = target.documents.iter().map(|d| d.doc_id.clone()).collect();
    for doc in backfill.documents {
        if seen.insert(doc.doc_id.clone()) {
            target.documents.push(doc);
        }
    }
    for username in backfill.forward_usernames {
        if !target.forward_usernames.contains(&username) {
            target.forward_usernames.push(username);
        }
    }
    for link in backfill.snowball_targets {
        if !target.snowball_targets.contains(&link) {
            target.snowball_targets.push(link);
        }
    }
}
