//! 规则标注器（Annotation Layer v1）：把既有规则/阈值/垂类算法产出为统一 Annotation。
//!
//! 只做“产出标注”；界面徽章由 `marks.rs` 的 BadgeProjector 从这里派生。
//! 入库同步阶段执行；模型/AI/主题标注器后续作为同接口适配器接入。

use crate::keywords::{self, FRAUD_THRESHOLD, GAMBLING_THRESHOLD};
use crate::quality::{is_keyword_stuffed, QualityTier};
use crate::video_vertical::evaluate_video_quality;
use serde_json::{json, Value};
use sousou_core::{
    AdmissionReview, Annotation, AnnotationContext, AnnotationSource, Annotator, DocKind,
    IndexedDocument, PeerReview, SubjectType, TgPeer,
};

pub const DOC_RULES_VERSION: &str = "rules-v1";
pub const PEER_RULES_VERSION: &str = "peer-rules-v1";

fn has_key(out: &[Annotation], key: &str) -> bool {
    out.iter().any(|a| a.key == key)
}

fn push_doc(out: &mut Vec<Annotation>, doc_id: &str, key: &str, value: impl Into<sousou_core::AnnotationValue>, evidence: Value) {
    if has_key(out, key) {
        return;
    }
    out.push(
        Annotation::content(doc_id, key, value)
            .with_version(DOC_RULES_VERSION)
            .with_evidence(evidence),
    );
}

fn media_kind_of(kind: DocKind) -> &'static str {
    match kind {
        DocKind::Video => "video",
        DocKind::Photo => "photo",
        DocKind::Audio => "audio",
        DocKind::File => "file",
        DocKind::Sticker => "sticker",
        _ => "none",
    }
}

fn has_media_kind(kind: DocKind) -> bool {
    matches!(kind, DocKind::Video | DocKind::Photo | DocKind::Audio | DocKind::File | DocKind::Sticker)
}

/// 事实层：内容类型、媒体类型、发布时间、是否带媒体、媒体码、来源主体。
pub struct FactAnnotator;

impl Annotator for FactAnnotator {
    fn id(&self) -> &'static str {
        "facts"
    }
    fn version(&self) -> &'static str {
        DOC_RULES_VERSION
    }
    fn keys(&self) -> &'static [&'static str] {
        &["doc_kind", "media_kind", "published_at", "has_media", "media_codes", "source_peer_id"]
    }

    fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation> {
        let doc = ctx.doc;
        let mut out = Vec::new();
        push_doc(&mut out, &doc.doc_id, "doc_kind", doc.doc_kind.as_str(), json!({"rule": "doc.doc_kind"}));
        push_doc(&mut out, &doc.doc_id, "media_kind", media_kind_of(doc.doc_kind), json!({"rule": "doc.doc_kind"}));
        push_doc(
            &mut out,
            &doc.doc_id,
            "published_at",
            doc.published_at.timestamp() as f64,
            json!({"rule": "doc.published_at"}),
        );
        push_doc(
            &mut out,
            &doc.doc_id,
            "has_media",
            has_media_kind(doc.doc_kind),
            json!({"rule": "doc.doc_kind"}),
        );
        if !doc.media_codes.is_empty() {
            push_doc(
                &mut out,
                &doc.doc_id,
                "media_codes",
                doc.media_codes.clone(),
                json!({"rule": "doc.media_codes"}),
            );
        }
        if doc.peer_id != 0 {
            push_doc(
                &mut out,
                &doc.doc_id,
                "source_peer_id",
                doc.peer_id as f64,
                json!({"rule": "doc.peer_id"}),
            );
        }
        out
    }
}

/// 安全风险：门禁原因 + 文本阈值 + 成人标记（与 ValueGate / keywords 同一套阈值）。
pub struct SafetyAnnotator;

impl Annotator for SafetyAnnotator {
    fn id(&self) -> &'static str {
        "safety"
    }
    fn version(&self) -> &'static str {
        DOC_RULES_VERSION
    }
    fn keys(&self) -> &'static [&'static str] {
        &[
            "adult",
            "safety_redline",
            "csam_suspect",
            "gambling",
            "fraud",
            "keyword_stuffing",
            "low_quality",
            "ad",
            "illegal",
        ]
    }

    fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation> {
        let doc = ctx.doc;
        let mut out = Vec::new();
        if doc.is_nsfw {
            push_doc(&mut out, &doc.doc_id, "adult", true, json!({"rule": "doc.is_nsfw"}));
        }
        let gate = doc.gate_reason.trim().to_ascii_lowercase();
        let gate_key = match gate.as_str() {
            "safety_redline" => Some("safety_redline"),
            "csam" | "csam_suspect" => Some("csam_suspect"),
            "gambling" | "ai_gambling" => Some("gambling"),
            "fraud" | "ai_fraud" => Some("fraud"),
            "keyword_stuffing" => Some("keyword_stuffing"),
            "low_value_noise" => Some("low_quality"),
            "lure_ad" | "promotion" | "cross_posted_ad" => Some("ad"),
            "policy" | "ai_illegal" => Some("illegal"),
            _ => None,
        };
        if let Some(key) = gate_key {
            push_doc(
                &mut out,
                &doc.doc_id,
                key,
                true,
                json!({"rule": "gate_reason", "gate_reason": doc.gate_reason.trim()}),
            );
        }
        if !matches!(doc.doc_kind, DocKind::Channel | DocKind::Group | DocKind::Bot) {
            let text = format!("{} {}", doc.title, doc.body);
            if keywords::gambling_score(&text) >= GAMBLING_THRESHOLD {
                push_doc(
                    &mut out,
                    &doc.doc_id,
                    "gambling",
                    true,
                    json!({"rule": "keywords.gambling_score", "threshold": GAMBLING_THRESHOLD}),
                );
            }
            if keywords::fraud_hits(&text) >= FRAUD_THRESHOLD {
                push_doc(
                    &mut out,
                    &doc.doc_id,
                    "fraud",
                    true,
                    json!({"rule": "keywords.fraud_hits", "threshold": FRAUD_THRESHOLD}),
                );
            }
            if is_keyword_stuffed(&doc.body) || is_keyword_stuffed(&text) {
                push_doc(
                    &mut out,
                    &doc.doc_id,
                    "keyword_stuffing",
                    true,
                    json!({"rule": "quality.is_keyword_stuffed"}),
                );
            }
        }
        out
    }
}

/// 视频垂类适配器：仅 Video 执行旧垂类质量评估（诱饵短片 / 短视频预览）。
pub struct VideoQualityAnnotator;

impl Annotator for VideoQualityAnnotator {
    fn id(&self) -> &'static str {
        "video_quality"
    }
    fn version(&self) -> &'static str {
        DOC_RULES_VERSION
    }
    fn keys(&self) -> &'static [&'static str] {
        &["lure", "short_preview"]
    }

    fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation> {
        let doc = ctx.doc;
        if doc.doc_kind != DocKind::Video {
            return Vec::new();
        }
        let mut out = Vec::new();
        let vq = evaluate_video_quality(doc.doc_kind, &doc.title, &doc.body, &doc.media_meta);
        if vq.is_bait_clip {
            push_doc(&mut out, &doc.doc_id, "lure", true, json!({"rule": "video_vertical.is_bait_clip"}));
        }
        if vq.is_short_preview {
            push_doc(&mut out, &doc.doc_id, "short_preview", true, json!({"rule": "video_vertical.is_short_preview"}));
        }
        out
    }
}

/// 关系结构：跨频道重复（调用方传入）+ 内容簇 ID（simhash 指纹）。
pub struct RelationAnnotator;

impl Annotator for RelationAnnotator {
    fn id(&self) -> &'static str {
        "relation"
    }
    fn version(&self) -> &'static str {
        DOC_RULES_VERSION
    }
    fn keys(&self) -> &'static [&'static str] {
        &["duplicate", "content_cluster_id"]
    }

    fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation> {
        let doc = ctx.doc;
        let mut out = Vec::new();
        if ctx.duplicate {
            push_doc(
                &mut out,
                &doc.doc_id,
                "duplicate",
                true,
                json!({"rule": "simhash_cross_channel"}),
            );
        }
        if doc.simhash != 0 {
            push_doc(
                &mut out,
                &doc.doc_id,
                "content_cluster_id",
                format!("{:016x}", doc.simhash),
                json!({"rule": "doc.simhash"}),
            );
        }
        out
    }
}

/// 对单条内容运行全部已注册规则标注器（顺序即徽章投影顺序）。
pub fn annotate_document(doc: &IndexedDocument, duplicate: bool) -> Vec<Annotation> {
    let ctx = AnnotationContext { doc, duplicate };
    let annotators: [&dyn Annotator; 4] = [
        &FactAnnotator,
        &SafetyAnnotator,
        &VideoQualityAnnotator,
        &RelationAnnotator,
    ];
    let mut out = Vec::new();
    for annotator in annotators {
        out.extend(annotator.annotate(&ctx));
    }
    out
}

fn peer_reason_key(code: &str) -> Option<&'static str> {
    match code {
        "gambling" | "ai_gambling" => Some("gambling"),
        "fraud" | "ai_fraud" => Some("fraud"),
        "csam" | "csam_suspect" => Some("csam_suspect"),
        "ai_illegal" | "policy" => Some("illegal"),
        "off_language" => Some("off_language"),
        "too_small" => Some("too_small"),
        "spam_directory" => Some("spam_directory"),
        "duplicate" => Some("duplicate"),
        "pure_ad" => Some("pure_ad"),
        "keyword_stuffing" => Some("keyword_stuffing"),
        "needs_human" => Some("needs_human"),
        _ => None,
    }
}

fn push_peer(out: &mut Vec<Annotation>, subject_id: &str, key: &str, evidence: Value) {
    if has_key(out, key) {
        return;
    }
    out.push(
        Annotation::new(SubjectType::Peer, subject_id.to_string(), key, true, AnnotationSource::Rule)
            .with_version(PEER_RULES_VERSION)
            .with_evidence(evidence),
    );
}

fn push_ai_flags(out: &mut Vec<Annotation>, subject_id: &str, result: &Value, rule: &str) {
    let flag = |k: &str| result.get(k).and_then(Value::as_bool).unwrap_or(false);
    if flag("is_gambling") {
        push_peer(out, subject_id, "gambling", json!({"rule": rule, "flag": "is_gambling"}));
    }
    if flag("is_fraud") {
        push_peer(out, subject_id, "fraud", json!({"rule": rule, "flag": "is_fraud"}));
    }
    if flag("is_other_illegal") {
        push_peer(out, subject_id, "illegal", json!({"rule": rule, "flag": "is_other_illegal"}));
    }
    if result
        .get("minor_risk")
        .and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("likely"))
    {
        push_peer(out, subject_id, "csam_suspect", json!({"rule": rule, "flag": "minor_risk", "value": "likely"}));
    }
    if flag("adult_content") {
        push_peer(out, subject_id, "adult", json!({"rule": rule, "flag": "adult_content"}));
    }
}

/// 主体（频道/群组）规则标注：成人/高仿/质量等级/审核原因/AI 初筛与人工结论。
pub fn annotate_peer(
    peer: Option<&TgPeer>,
    review: Option<&PeerReview>,
    admission: Option<&AdmissionReview>,
) -> Vec<Annotation> {
    let subject_id = peer
        .map(|p| p.id.to_string())
        .or_else(|| review.map(|r| r.peer_id.to_string()))
        .or_else(|| admission.map(|a| a.chat_id.to_string()));
    let Some(subject_id) = subject_id else {
        return Vec::new();
    };
    let mut out: Vec<Annotation> = Vec::new();
    if let Some(p) = peer {
        if p.is_nsfw {
            push_peer(&mut out, &subject_id, "adult", json!({"rule": "peer.is_nsfw"}));
        }
        if p.impersonation_risk {
            push_peer(&mut out, &subject_id, "impersonation", json!({"rule": "peer.impersonation_risk"}));
        }
        match QualityTier::of(p.quality_score) {
            QualityTier::Invalid => {
                push_peer(&mut out, &subject_id, "invalid", json!({"rule": "peer.quality_score", "tier": "invalid"}));
            }
            QualityTier::Low => {
                push_peer(&mut out, &subject_id, "low_quality", json!({"rule": "peer.quality_score", "tier": "low"}));
            }
            _ => {}
        }
    }
    if let Some(r) = review {
        let code = r.reason_code.trim().to_ascii_lowercase();
        if let Some(key) = peer_reason_key(&code) {
            push_peer(
                &mut out,
                &subject_id,
                key,
                json!({"rule": "peer_review.reason_code", "reason_code": r.reason_code.trim(), "source": r.source}),
            );
        }
    }
    if let Some(a) = admission {
        push_ai_flags(&mut out, &subject_id, &a.ai_result, "admission.ai_result");
        push_ai_flags(&mut out, &subject_id, &a.human_result, "admission.human_result");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use sousou_core::{MediaMeta, PeerReview};

    fn sample_doc(kind: DocKind, body: &str) -> IndexedDocument {
        IndexedDocument {
            doc_id: "doc:1".to_string(),
            doc_kind: kind,
            peer_id: -1001,
            peer_username: Some("demo".into()),
            peer_title: "Demo".into(),
            message_id: Some(1),
            url: "https://t.me/demo/1".into(),
            title: "标题".into(),
            body: body.to_string(),
            media_codes: vec!["SSNI-888".into()],
            media_meta: MediaMeta::default(),
            media_fingerprint: 7,
            is_nsfw: false,
            has_vector: false,
            tier: String::new(),
            views: 0,
            forwards: 0,
            replies: 0,
            impressions: 0,
            clicks: 0,
            simhash: 0xabc,
            status: "indexed".into(),
            gate_reason: String::new(),
            published_at: Utc::now(),
            indexed_at: Utc::now(),
        }
    }

    #[test]
    fn document_annotations_cover_facts_safety_and_relation() {
        let mut doc = sample_doc(DocKind::Video, "普通资源分享");
        doc.gate_reason = "gambling".into();
        doc.is_nsfw = true;
        let anns = annotate_document(&doc, true);
        let keys: Vec<&str> = anns.iter().map(|a| a.key.as_str()).collect();
        for expected in ["doc_kind", "media_kind", "published_at", "media_codes", "adult", "gambling", "duplicate", "content_cluster_id"] {
            assert!(keys.contains(&expected), "missing {expected}: {keys:?}");
        }
        assert_eq!(anns.iter().find(|a| a.key == "media_kind").unwrap().value.as_str(), Some("video"));
        assert!(anns.iter().all(|a| a.source == AnnotationSource::Rule && a.source_version == DOC_RULES_VERSION));
        assert!(anns.iter().all(|a| !a.evidence.as_object().map(|o| o.is_empty()).unwrap_or(true)));
    }

    #[test]
    fn video_only_marks_do_not_leak_to_other_kinds() {
        let photo = sample_doc(DocKind::Photo, "好看的图片");
        let anns = annotate_document(&photo, false);
        assert!(anns.iter().all(|a| a.key != "lure" && a.key != "short_preview"));
        assert_eq!(anns.iter().find(|a| a.key == "has_media").unwrap().value, sousou_core::AnnotationValue::Bool(true));
    }

    #[test]
    fn peer_annotations_map_review_and_ai_flags() {
        let review = PeerReview {
            peer_id: -1001,
            verdict: "reject".into(),
            reason_code: "gambling".into(),
            source: "admin".into(),
            note: String::new(),
            reviewed_at: Utc::now(),
        };
        let anns = annotate_peer(None, Some(&review), None);
        assert!(anns.iter().any(|a| a.key == "gambling" && a.subject_type == SubjectType::Peer));
        assert!(anns.iter().all(|a| a.subject_id == "-1001"));
    }
}