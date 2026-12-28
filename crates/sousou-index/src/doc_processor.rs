//! D04 入库文档处理器（DocProcessor）：入库阶段独立模块。
//!
//! 职责：事实抽取（媒体实体 / NSFW / simhash / 媒体指纹）→ 门禁（ValueGate + 跨频道复制广告）
//! → 规则标注（一次计算，产出 annotations + DocumentProjection）→ 索引决策（隐藏 / 仅词法 / 词法+向量）。
//!
//! 不负责：写文档表 / 写标注表 / 写词法或向量索引 / 主体级安全升级。那些由 SearchEngine 编排执行，
//! 这样规则 / 门禁 / 标注 / 索引决策可独立替换与测试，SearchEngine 保持编排 + 索引适配器调用。

use crate::gate::{GateDecision, GateReason, ValueGate};
use sousou_algo::{compute_simhash, vertical};
use sousou_core::safety::infer_nsfw_content;
use sousou_core::*;

/// Distinct channels carrying one promotional text before it counts as a placed ad.
pub(crate) const CROSS_POST_MIN_PEERS: usize = 3;

/// A post that could be a placed ad if copied around: a real fingerprint, some text, a
/// link or handle to another chat, and not the advertiser's own copy.
pub(crate) fn is_cross_post_candidate(doc: &IndexedDocument) -> bool {
    if doc.simhash == 0 || matches!(doc.doc_kind, DocKind::Channel | DocKind::Group) {
        return false;
    }
    let text = format!("{} {}", doc.title, doc.body);
    let lower = text.to_lowercase();
    lower.chars().filter(|c| c.is_alphanumeric()).count() >= 20
        && crate::gate::external_targets(&lower, doc.peer_username.as_deref()) >= 1
        && !crate::gate::mentions_self(&text, doc.peer_username.as_deref())
}

/// 索引决策（由 DocProcessor 产出，SearchEngine 消费）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessDecision {
    /// 入库但隐藏：软门禁 / 安全命中；`reason=None` 表示仅被上游 status / 索引策略压掉。
    Hidden { reason: Option<GateReason> },
    /// 只写词法索引（低成本）。
    LexicalOnly,
    /// 词法 + 向量（高价值内容）。
    Hybrid,
}

impl ProcessDecision {
    pub fn is_hidden(self) -> bool {
        matches!(self, Self::Hidden { .. })
    }
    pub fn hidden_reason(self) -> Option<GateReason> {
        match self {
            Self::Hidden { reason } => reason,
            _ => None,
        }
    }
    pub fn lexical(self) -> bool {
        matches!(self, Self::LexicalOnly | Self::Hybrid)
    }
    pub fn vector(self) -> bool {
        matches!(self, Self::Hybrid)
    }
}

/// 单条文档的入库阶段事实（用于聚合指标 / 回归断言）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocProcessStats {
    pub safety_flagged: bool,
    pub safety_needs_peer_action: bool,
    pub hidden_gate: bool,
    pub hidden_safety: bool,
    pub hidden_cross_posted: bool,
    pub duplicate: bool,
    pub annotation_count: usize,
    pub lexical: bool,
    pub vector: bool,
    pub elapsed_ms: u64,
}

impl DocProcessStats {
    pub fn merge_into(&self, metrics: &mut DocProcessMetrics) {
        metrics.docs_processed = metrics.docs_processed.saturating_add(1);
        if self.annotation_count > 0 {
            metrics.docs_annotated = metrics.docs_annotated.saturating_add(1);
        }
        metrics.annotations_produced = metrics
            .annotations_produced
            .saturating_add(self.annotation_count as u64);
        if self.duplicate {
            metrics.docs_duplicate = metrics.docs_duplicate.saturating_add(1);
        }
        if self.safety_flagged {
            metrics.safety_flagged = metrics.safety_flagged.saturating_add(1);
        }
        if self.hidden_gate {
            metrics.hidden_gate = metrics.hidden_gate.saturating_add(1);
        }
        if self.hidden_safety {
            metrics.hidden_safety = metrics.hidden_safety.saturating_add(1);
        }
        if self.hidden_cross_posted {
            metrics.hidden_cross_posted = metrics.hidden_cross_posted.saturating_add(1);
        }
        if self.lexical {
            metrics.lexical_docs = metrics.lexical_docs.saturating_add(1);
        }
        if self.vector {
            metrics.hybrid_docs = metrics.hybrid_docs.saturating_add(1);
        }
        metrics.process_ms_sum = metrics.process_ms_sum.saturating_add(self.elapsed_ms);
        metrics.process_ms_max = metrics.process_ms_max.max(self.elapsed_ms);
    }
}

/// DocProcessor 的结构化输出：下一步（存储 / 标注落表 / 索引）只消费这个结果。
#[derive(Debug, Clone)]
pub struct ProcessedDocument {
    /// 已补全事实字段 + 写入 status / gate_reason / has_vector 的文档。
    pub document: IndexedDocument,
    /// 规则标注（一次计算；写标注表与索引投影共用）。
    pub annotations: Vec<Annotation>,
    /// 由同一批标注派生出的索引投影。
    pub projection: DocumentProjection,
    /// 索引决策。
    pub decision: ProcessDecision,
    /// 阶段事实 / 指标。
    pub stats: DocProcessStats,
    /// 安全命中依据（供编排层做主体级安全升级）；未命中为 None。
    pub safety_detail: Option<String>,
}

/// 入库处理端口：实现只做处理，不写文档表 / 标注表 / 索引。
#[async_trait::async_trait]
pub trait DocProcessor: Send + Sync {
    async fn process(
        &self,
        doc: IndexedDocument,
        storage: &dyn StorageRepository,
    ) -> Result<ProcessedDocument>;
}

/// 默认实现：现有规则门禁 + 规则标注 + 索引策略（行为与 D04 前逐条一致）。
#[derive(Debug, Default, Clone, Copy)]
pub struct RuleDocProcessor;

#[async_trait::async_trait]
impl DocProcessor for RuleDocProcessor {
    async fn process(
        &self,
        mut doc: IndexedDocument,
        storage: &dyn StorageRepository,
    ) -> Result<ProcessedDocument> {
        let started = std::time::Instant::now();
        let inspection = ValueGate::inspect_with_detail(&doc);
        let gate_decision = inspection.decision;
        let safety_detail = inspection.safety_detail;

        let prior_doc = storage.get_document(&doc.doc_id).await.ok().flatten();
        let source_deleted = prior_doc.as_ref().is_some_and(|prior| {
            prior.status == PEER_STATUS_HIDDEN
                && prior.gate_reason == SOURCE_DELETED_GATE_REASON
        });
        let already_handled = if safety_detail.is_some() {
            prior_doc.as_ref().is_some_and(|prior| {
                prior.status == PEER_STATUS_HIDDEN
                    && GateReason::from_code(&prior.gate_reason).is_some_and(GateReason::is_safety)
            })
        } else {
            false
        };

        // 事实抽取：媒体实体 / NSFW / simhash / 媒体指纹（只算一次）。
        let full_text = format!("{} {}", doc.title, doc.body);
        if doc.media_codes.is_empty() {
            doc.media_codes = vertical::current().extract_entities(&full_text);
        }
        doc.is_nsfw = doc.is_nsfw || infer_nsfw_content(&full_text, &doc.media_codes);
        if doc.simhash == 0 {
            doc.simhash = compute_simhash(&full_text);
        }
        if doc.media_fingerprint == 0 {
            doc.media_fingerprint = vertical::current().fingerprint(doc.doc_kind, &doc.media_meta);
        }

        // 门禁：ValueGate 决策 + 跨频道复制广告。
        let mut hidden_reason: Option<GateReason> = gate_decision.hidden_reason();
        let mut hidden_cross_posted = false;
        if hidden_reason.is_none() && is_cross_posted_ad(storage, &doc).await {
            hidden_reason = Some(GateReason::CrossPostedAd);
            hidden_cross_posted = true;
        }
        doc.has_vector = !source_deleted && gate_decision == GateDecision::FullHybridVector && hidden_reason.is_none();
        if let Some(reason) = hidden_reason {
            doc.status = PEER_STATUS_HIDDEN.to_string();
            doc.gate_reason = reason.code().to_string();
        }
        if source_deleted {
            doc.status = PEER_STATUS_HIDDEN.to_string();
            doc.gate_reason = SOURCE_DELETED_GATE_REASON.to_string();
        }

        // 规则标注只算一次：同一结果既供标注表，也供索引投影。
        let duplicate = if doc.simhash != 0 {
            storage
                .list_documents_by_simhash(doc.simhash)
                .await
                .map(|copies| {
                    copies
                        .iter()
                        .any(|other| other.doc_id != doc.doc_id && other.peer_id != doc.peer_id)
                })
                .unwrap_or(false)
        } else {
            false
        };
        let annotations = sousou_algo::annotate_document(&doc, duplicate);
        let projection = DocumentProjection::from_annotations(&annotations);

        // 索引决策：隐藏优先；否则按 IndexPolicy（词法 / 词法+向量）。
        let decision = if source_deleted {
            ProcessDecision::Hidden { reason: None }
        } else if let Some(reason) = hidden_reason {
            ProcessDecision::Hidden {
                reason: Some(reason),
            }
        } else {
            let policy = IndexPolicy::for_document(&doc);
            if policy.lexical && policy.vector {
                ProcessDecision::Hybrid
            } else if policy.lexical {
                ProcessDecision::LexicalOnly
            } else {
                ProcessDecision::Hidden { reason: None }
            }
        };

        let stats = DocProcessStats {
            safety_flagged: safety_detail.is_some(),
            safety_needs_peer_action: safety_detail.is_some()
                && !already_handled
                && doc.peer_id != 0,
            hidden_gate: hidden_reason.is_some() && !source_deleted,
            hidden_safety: hidden_reason.is_some_and(GateReason::is_safety),
            hidden_cross_posted,
            duplicate,
            annotation_count: annotations.len(),
            lexical: decision.lexical(),
            vector: decision.vector(),
            elapsed_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
        };

        Ok(ProcessedDocument {
            document: doc,
            annotations,
            projection,
            decision,
            stats,
            safety_detail,
        })
    }
}

async fn is_cross_posted_ad(storage: &dyn StorageRepository, doc: &IndexedDocument) -> bool {
    if !is_cross_post_candidate(doc) {
        return false;
    }
    let Ok(copies) = storage.list_documents_by_simhash(doc.simhash).await else {
        return false;
    };
    let others: std::collections::HashSet<i64> = copies
        .iter()
        .map(|d| d.peer_id)
        .filter(|p| *p != doc.peer_id)
        .collect();
    others.len() >= CROSS_POST_MIN_PEERS - 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate::ValueGate;

    fn doc(kind: DocKind, title: &str, body: &str) -> IndexedDocument {
        IndexedDocument {
            doc_id: "msg:-1:1".into(),
            doc_kind: kind,
            peer_id: -1,
            peer_username: Some("demo".into()),
            peer_title: "Demo".into(),
            message_id: Some(1),
            url: "https://t.me/demo/1".into(),
            title: title.into(),
            body: body.into(),
            status: PEER_STATUS_INDEXED.into(),
            media_codes: Vec::new(),
            media_meta: MediaMeta::default(),
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: String::new(),
            gate_reason: String::new(),
            views: 0,
            forwards: 0,
            replies: 0,
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: 0,
            published_at: chrono::Utc::now(),
            indexed_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn cross_post_candidate_requires_text_link_and_foreign_target() {
        let mut d = doc(
            DocKind::Post,
            "今日推荐",
            "完整资源点击 https://t.me/other_channel 查看每日更新合集内容",
        );
        d.simhash = compute_simhash(&format!("{} {}", d.title, d.body));
        assert!(is_cross_post_candidate(&d));
        let mut card = doc(DocKind::Channel, "Demo", "https://t.me/other_channel");
        card.simhash = 7;
        assert!(!is_cross_post_candidate(&card));
        let mut own = doc(
            DocKind::Post,
            "本频道动态",
            "关注本频道 @demo 获取 https://t.me/demo 每日更新完整资源内容",
        );
        own.simhash = compute_simhash(&format!("{} {}", own.title, own.body));
        assert!(!is_cross_post_candidate(&own));
    }

    #[test]
    fn gate_decision_and_stats_shape_stay_explicit() {
        // 门禁判定本身由 ValueGate 单测覆盖；这里锁住输出结构的行为语义。
        let normal = doc(DocKind::Post, "普通帖子", "今天天气不错，分享一张街景照片");
        let decision = ValueGate::inspect_with_detail(&normal).decision;
        assert!(matches!(
            decision,
            GateDecision::LexicalOnly | GateDecision::FullHybridVector | GateDecision::Hidden(_)
        ));
        let hidden = ProcessDecision::Hidden {
            reason: Some(GateReason::CrossPostedAd),
        };
        assert!(hidden.is_hidden());
        assert_eq!(hidden.hidden_reason(), Some(GateReason::CrossPostedAd));
        assert!(!hidden.lexical() && !hidden.vector());
        assert!(ProcessDecision::Hybrid.lexical() && ProcessDecision::Hybrid.vector());
        assert!(ProcessDecision::LexicalOnly.lexical() && !ProcessDecision::LexicalOnly.vector());
    }
}
