//! RI-03：增量同步契约（缺口检测 / 有界回填 / 变更缓冲覆盖层）。
//!
//! 本模块只定义纯逻辑与领域对象；持久化由 `StorageRepository` 的 crawl_checkpoints /
//! crawl_sync_changes 端口完成，执行编排在 `sousou-crawler`。
//! 仅面向能按消息序列读取历史/回填的通道（WebMirror / MTProto）；Bot API 不纳入。

use crate::models::IndexedDocument;
use crate::SousouError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// 源消息已删除：数据面保留行、检索面隐藏，重复回填不能将其复活。
pub const SOURCE_DELETED_GATE_REASON: &str = "source_deleted";

/// 一段待回填的缺失消息区间（闭区间，按 message id 递增）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CrawlGap {
    pub low: i64,
    pub high: i64,
}

impl CrawlGap {
    pub fn new(low: i64, high: i64) -> Option<Self> {
        (low > 0 && high >= low).then_some(Self { low, high })
    }

    pub fn len(self) -> i64 {
        (self.high - self.low + 1).max(0)
    }
}

/// 刷新首屏相对上次水位缺失的可回填区间。
///
/// 只有“水位之后、首屏最旧消息之前”的区间可通过 `?before=` 可靠回填；
/// 首屏内部由删除/服务消息造成的空洞不作为永久缺口反复追补。
pub fn detect_message_gap(watermark: i64, message_ids: &[i64]) -> Option<CrawlGap> {
    if watermark <= 0 {
        return None;
    }
    let oldest_observed = message_ids.iter().copied().filter(|id| *id > 0).min()?;
    let low = watermark.saturating_add(1);
    (oldest_observed > low).then_some(CrawlGap {
        low,
        high: oldest_observed - 1,
    })
}

/// 合并并规范化待回填区间（排序、去重、合并重叠/相邻区间）。
pub fn merge_crawl_gaps(existing: &[CrawlGap], incoming: impl IntoIterator<Item = CrawlGap>) -> Vec<CrawlGap> {
    let mut all: Vec<CrawlGap> = existing
        .iter()
        .copied()
        .chain(incoming)
        .filter(|g| g.low > 0 && g.high >= g.low)
        .collect();
    all.sort_by_key(|g| (g.low, g.high));
    let mut out: Vec<CrawlGap> = Vec::new();
    for gap in all {
        if let Some(last) = out.last_mut() {
            if gap.low <= last.high.saturating_add(1) {
                last.high = last.high.max(gap.high);
                continue;
            }
        }
        out.push(gap);
    }
    out
}

/// 一次有界回填后，根据实际取到的最小 message id 收窄剩余缺口。
/// 成功但无任何消息（区间仅含已删除/不可见消息）视为缺口已检查完毕。
pub fn advance_crawl_gap(gap: CrawlGap, fetched_message_ids: &[i64]) -> Option<CrawlGap> {
    if gap.low <= 0 || gap.high < gap.low {
        return None;
    }
    let Some(oldest_fetched) = fetched_message_ids.iter().copied().filter(|id| *id > 0).min() else {
        return None;
    };
    if oldest_fetched <= gap.low {
        return None;
    }
    let high = (oldest_fetched - 1).min(gap.high);
    (high >= gap.low).then_some(CrawlGap { low: gap.low, high })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrawlSyncChangeKind {
    Delete,
    Edit,
}

impl CrawlSyncChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Edit => "edit",
        }
    }

    pub fn from_code(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "delete" => Some(Self::Delete),
            "edit" => Some(Self::Edit),
            _ => None,
        }
    }
}

/// 回填/同步窗口内到达的源侧变更。`dedupe_key` 由事件源按稳定身份生成，重试幂等。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrawlSyncChange {
    #[serde(default)]
    pub id: i64,
    pub subject_key: String,
    pub doc_id: String,
    #[serde(default)]
    pub message_id: Option<i64>,
    pub kind: CrawlSyncChangeKind,
    /// delete 可为空；edit 携带同一 `IndexedDocument` 的完整 JSON。
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
    pub dedupe_key: String,
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub applied_at: Option<DateTime<Utc>>,
}

impl CrawlSyncChange {
    pub fn delete(
        subject_key: impl Into<String>,
        doc_id: impl Into<String>,
        message_id: Option<i64>,
        dedupe_key: impl Into<String>,
    ) -> Self {
        Self {
            id: 0,
            subject_key: subject_key.into(),
            doc_id: doc_id.into(),
            message_id,
            kind: CrawlSyncChangeKind::Delete,
            payload: None,
            dedupe_key: dedupe_key.into(),
            created_at: None,
            applied_at: None,
        }
    }

    pub fn edit(
        subject_key: impl Into<String>,
        document: &IndexedDocument,
        dedupe_key: impl Into<String>,
    ) -> Result<Self, SousouError> {
        let payload = serde_json::to_value(document)
            .map_err(|e| SousouError::Config(format!("serialize sync edit payload failed: {e}")))?;
        Ok(Self {
            id: 0,
            subject_key: subject_key.into(),
            doc_id: document.doc_id.clone(),
            message_id: document.message_id,
            kind: CrawlSyncChangeKind::Edit,
            payload: Some(payload),
            dedupe_key: dedupe_key.into(),
            created_at: None,
            applied_at: None,
        })
    }
}

/// 将未应用变更与历史删除墓碑折叠成批处理覆盖层：删除优先于编辑/回填。
#[derive(Debug, Default, Clone)]
pub struct SyncOverlay {
    deleted: HashSet<String>,
    edits: HashMap<String, IndexedDocument>,
}

impl SyncOverlay {
    pub fn is_deleted(&self, doc_id: &str) -> bool {
        self.deleted.contains(doc_id)
    }

    pub fn is_empty(&self) -> bool {
        self.deleted.is_empty() && self.edits.is_empty()
    }
}

/// `pending` 应为按 id 升序的未应用变更；`tombstones` 是主体全部 delete 变更（含已应用）。
pub fn build_sync_overlay(
    pending: &[CrawlSyncChange],
    tombstones: &[CrawlSyncChange],
) -> Result<SyncOverlay, SousouError> {
    let mut overlay = SyncOverlay::default();
    for change in tombstones.iter().chain(pending.iter()) {
        if change.kind == CrawlSyncChangeKind::Delete {
            overlay.deleted.insert(change.doc_id.clone());
        }
    }
    let mut ordered: Vec<&CrawlSyncChange> = pending.iter().collect();
    ordered.sort_by_key(|c| c.id);
    for change in ordered {
        if change.kind != CrawlSyncChangeKind::Edit || overlay.deleted.contains(&change.doc_id) {
            continue;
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
        overlay.edits.insert(change.doc_id.clone(), doc);
    }
    Ok(overlay)
}

/// 在回填批次入库前套用删除/编辑覆盖层；返回被覆盖的文档数。
pub fn apply_sync_overlay(docs: &mut [IndexedDocument], overlay: &SyncOverlay) -> usize {
    let mut changed = 0usize;
    for doc in docs.iter_mut() {
        if overlay.deleted.contains(&doc.doc_id) {
            if doc.status != crate::models::PEER_STATUS_HIDDEN
                || doc.gate_reason != SOURCE_DELETED_GATE_REASON
            {
                doc.status = crate::models::PEER_STATUS_HIDDEN.to_string();
                doc.gate_reason = SOURCE_DELETED_GATE_REASON.to_string();
                changed += 1;
            }
        } else if let Some(edit) = overlay.edits.get(&doc.doc_id) {
            let mut next = edit.clone();
            if next.tier.trim().is_empty() {
                next.tier = doc.tier.clone();
            }
            *doc = next;
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gap(low: i64, high: i64) -> CrawlGap {
        CrawlGap { low, high }
    }

    #[test]
    fn detects_only_recoverable_watermark_to_first_page_gap() {
        assert_eq!(detect_message_gap(100, &[121, 122, 125]), Some(gap(101, 120)));
        assert_eq!(detect_message_gap(100, &[101, 102]), None);
        assert_eq!(detect_message_gap(100, &[95, 100]), None);
        assert_eq!(detect_message_gap(0, &[121, 122]), None);
    }

    #[test]
    fn merges_and_advances_bounded_gap_without_expanding() {
        let merged = merge_crawl_gaps(
            &[gap(101, 110), gap(201, 210)],
            [gap(108, 120), gap(211, 215)],
        );
        assert_eq!(merged, vec![gap(101, 120), gap(201, 215)]);

        // 本轮回填到 116 就达到预算：剩余缺口收窄到 101..115。
        assert_eq!(advance_crawl_gap(gap(101, 120), &[116, 117, 118]), Some(gap(101, 115)));
        // 已到达缺口下界：关闭；空结果也关闭（只有不可见/已删除消息）。
        assert_eq!(advance_crawl_gap(gap(101, 120), &[95, 101]), None);
        assert_eq!(advance_crawl_gap(gap(101, 120), &[]), None);
    }

    #[test]
    fn delete_tombstone_wins_over_edit_and_hides_backfill_batch() {
        let doc = |id: &str, msg: i64, body: &str| IndexedDocument {
            doc_id: id.into(),
            doc_kind: crate::models::DocKind::Post,
            peer_id: -1,
            peer_username: Some("demo".into()),
            peer_title: "Demo".into(),
            message_id: Some(msg),
            url: format!("https://t.me/demo/{msg}"),
            title: body.into(),
            body: body.into(),
            media_codes: vec![],
            media_meta: crate::models::MediaMeta::default(),
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: "G".into(),
            status: crate::models::PEER_STATUS_INDEXED.into(),
            gate_reason: String::new(),
            views: 0,
            forwards: 0,
            replies: 0,
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: 0,
            published_at: Utc::now(),
            indexed_at: Utc::now(),
        };
        let edited = doc("msg:-1:2", 2, "edited");
        let delete = CrawlSyncChange::delete("@demo", "msg:-1:1", Some(1), "del:1");
        let edit = CrawlSyncChange::edit("@demo", &edited, "edit:2").unwrap();
        let overlay = build_sync_overlay(&[delete.clone(), edit], &[delete]).unwrap();
        let mut batch = vec![doc("msg:-1:1", 1, "original"), doc("msg:-1:2", 2, "old")];
        assert_eq!(apply_sync_overlay(&mut batch, &overlay), 2);
        assert_eq!(batch[0].status, crate::models::PEER_STATUS_HIDDEN);
        assert_eq!(batch[0].gate_reason, SOURCE_DELETED_GATE_REASON);
        assert_eq!(batch[1].body, "edited");
    }
}
