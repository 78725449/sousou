//! RI-03：采集侧增量同步编排（覆盖层 + 回填后变更回放）。
//!
//! 纯逻辑在 `sousou_core::incremental_sync`；这里只负责读取存储缓冲并在统一的
//! `IndexPort::publish_documents_with_checkpoint` 发布口套用，不新建第二条入库链。

use sousou_core::*;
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
    engine: &dyn IndexPort,
    subject_key: &str,
    owner_node: &str,
    lease: Option<&TaskLease>,
) -> Result<SyncReplaySummary> {
    let mut summary = SyncReplaySummary::default();
    for _ in 0..8 {
        // `false` 表示已无待处理变更或本轮未确认任何变更，回放结束。
        if !replay_pending_round(engine, subject_key, owner_node, lease, &mut summary).await? {
            break;
        }
    }
    Ok(summary)
}

/// 回放一轮未应用变更：读取同一批 pending 与墓碑，逐条收集发布稿，随后发布并确认。
/// 返回 `false` 表示本轮应当结束整个回放（无待处理变更或没有任何变更被确认）。
async fn replay_pending_round(
    engine: &dyn IndexPort,
    subject_key: &str,
    owner_node: &str,
    lease: Option<&TaskLease>,
    summary: &mut SyncReplaySummary,
) -> Result<bool> {
    let pending = engine
        .storage()
        .list_pending_crawl_sync_changes(subject_key, 500)
        .await?;
    if pending.is_empty() {
        return Ok(false);
    }
    let tombstones = engine
        .storage()
        .list_crawl_sync_deletions(subject_key)
        .await?;
    let deleted: HashSet<&str> = tombstones.iter().map(|c| c.doc_id.as_str()).collect();
    let mut docs_to_publish: HashMap<String, IndexedDocument> = HashMap::new();
    let mut applied_ids: Vec<i64> = Vec::with_capacity(pending.len());

    for change in &pending {
        collect_sync_change(
            engine,
            change,
            &deleted,
            summary,
            &mut docs_to_publish,
        )
        .await?;
        applied_ids.push(change.id);
    }

    if !docs_to_publish.is_empty() {
        let docs: Vec<IndexedDocument> = docs_to_publish.into_values().collect();
        engine
            .publish_documents_with_checkpoint(docs, None, owner_node, lease)
            .await?;
    }
    let marked = engine
        .storage()
        .mark_crawl_sync_changes_applied(subject_key, &applied_ids)
        .await?;
    summary.applied += marked;
    Ok(marked != 0)
}

/// 处理单条待应用变更：累加 deletes/edits 计数，并把需要发布的文档写入 `docs_to_publish`。
async fn collect_sync_change(
    engine: &dyn IndexPort,
    change: &CrawlSyncChange,
    deleted: &HashSet<&str>,
    summary: &mut SyncReplaySummary,
    docs_to_publish: &mut HashMap<String, IndexedDocument>,
) -> Result<()> {
    match change.kind {
        CrawlSyncChangeKind::Delete => {
            summary.deletes += 1;
            collect_deleted_document(engine, change, docs_to_publish).await?;
        }
        CrawlSyncChangeKind::Edit => {
            summary.edits += 1;
            collect_edited_document(engine, change, deleted, docs_to_publish).await?;
        }
    }
    Ok(())
}

/// 删除变更：把仍未被隐藏标记为源删除的文档改成隐藏并待发布；找不到文档则忽略。
async fn collect_deleted_document(
    engine: &dyn IndexPort,
    change: &CrawlSyncChange,
    docs_to_publish: &mut HashMap<String, IndexedDocument>,
) -> Result<()> {
    if let Some(mut doc) = engine.storage().get_document(&change.doc_id).await?
        && (doc.status != PEER_STATUS_HIDDEN
            || doc.gate_reason != SOURCE_DELETED_GATE_REASON)
    {
        doc.status = PEER_STATUS_HIDDEN.to_string();
        doc.gate_reason = SOURCE_DELETED_GATE_REASON.to_string();
        docs_to_publish.insert(doc.doc_id.clone(), doc);
    }
    Ok(())
}

/// 编辑变更：墓碑优先于编辑；校验 payload 后按需放入待发布集合。
async fn collect_edited_document(
    engine: &dyn IndexPort,
    change: &CrawlSyncChange,
    deleted: &HashSet<&str>,
    docs_to_publish: &mut HashMap<String, IndexedDocument>,
) -> Result<()> {
    if deleted.contains(change.doc_id.as_str()) {
        // 删除优先：不允许编辑把已删除/待删除内容复活。
        return Ok(());
    }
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
        .storage()
        .get_document(&doc.doc_id)
        .await?
        .is_some_and(|prior| {
            prior.status == PEER_STATUS_HIDDEN
                && prior.gate_reason == SOURCE_DELETED_GATE_REASON
        });
    if !prior_deleted {
        docs_to_publish.insert(doc.doc_id.clone(), doc);
    }
    Ok(())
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
