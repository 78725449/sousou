//! 规则标注器（Annotation Layer v1）：把既有规则/阈值/垂类算法产出为统一 Annotation。
//!
//! 只做“产出标注”；界面徽章由 `marks.rs` 的 BadgeProjector 从这里派生。
//! 入库同步阶段执行；模型/AI/主题标注器后续作为同接口适配器接入。
//!
//! 契约要点（2026-12-22 偏差收口）：
//! - 只产判断 / 结论类标注，事实字段（doc_kind / published_at / has_media / media_codes /
//!   source_peer_id）不写标注表，保留在文档与索引里；
//! - 五类内容适配器（Video / Photo / Audio / Post·Article·Message / File·Sticker）按 `doc_kind`
//!   分派，统一经 `AnnotatorRegistry` 注册；
//! - 主体审核结论来源必须可区分：规则 = Rule，AI = Model，人工 = Human；
//!   同一批输出中高优先级（人工 > 规则 > 模型）覆盖低优先级。

use sousou_core::safety::{self, FRAUD_THRESHOLD, GAMBLING_THRESHOLD};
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

fn push_doc(
    out: &mut Vec<Annotation>,
    doc_id: &str,
    key: &str,
    value: impl Into<sousou_core::AnnotationValue>,
    evidence: Value,
) {
    if has_key(out, key) {
        return;
    }
    out.push(
        Annotation::content(doc_id, key, value)
            .with_version(DOC_RULES_VERSION)
            .with_evidence(evidence),
    );
}

fn upsert_annotation(out: &mut Vec<Annotation>, ann: Annotation) {
    if let Some(pos) = out.iter().position(|a| a.key == ann.key) {
        if ann.source.priority() > out[pos].source.priority()
            || (ann.source == out[pos].source && ann.value != out[pos].value)
        {
            out[pos] = ann;
        }
    } else {
        out.push(ann);
    }
}

fn push_peer(
    out: &mut Vec<Annotation>,
    subject_id: &str,
    key: &str,
    value: bool,
    source: AnnotationSource,
    evidence: Value,
) {
    let ann = Annotation::new(
        SubjectType::Peer,
        subject_id.to_string(),
        key,
        value,
        source,
    )
    .with_version(PEER_RULES_VERSION)
    .with_evidence(evidence);
    upsert_annotation(out, ann);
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
            if safety::gambling_score(&text) >= GAMBLING_THRESHOLD {
                push_doc(
                    &mut out,
                    &doc.doc_id,
                    "gambling",
                    true,
                    json!({"rule": "keywords.gambling_score", "threshold": GAMBLING_THRESHOLD}),
                );
            }
            if safety::fraud_hits(&text) >= FRAUD_THRESHOLD {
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

/// 图片适配器：仅处理 Photo；缺尺寸与文件大小等可用元数据时视为低质（不重复事实字段）。
pub struct PhotoAnnotator;

impl Annotator for PhotoAnnotator {
    fn id(&self) -> &'static str {
        "photo"
    }
    fn version(&self) -> &'static str {
        DOC_RULES_VERSION
    }
    fn keys(&self) -> &'static [&'static str] {
        &["low_quality"]
    }
    fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation> {
        let doc = ctx.doc;
        if doc.doc_kind != DocKind::Photo {
            return Vec::new();
        }
        let mut out = Vec::new();
        let has_dims = doc.media_meta.width.unwrap_or(0) > 0 && doc.media_meta.height.unwrap_or(0) > 0;
        let has_size = doc.media_meta.file_size_bytes.unwrap_or(0) > 0;
        if !has_dims && !has_size {
            push_doc(
                &mut out,
                &doc.doc_id,
                "low_quality",
                true,
                json!({"rule": "photo.missing_media_meta"}),
            );
        }
        out
    }
}

/// 音频适配器：仅处理 Audio；缺时长与文件大小等可用元数据时视为低质。
pub struct AudioAnnotator;

impl Annotator for AudioAnnotator {
    fn id(&self) -> &'static str {
        "audio"
    }
    fn version(&self) -> &'static str {
        DOC_RULES_VERSION
    }
    fn keys(&self) -> &'static [&'static str] {
        &["low_quality"]
    }
    fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation> {
        let doc = ctx.doc;
        if doc.doc_kind != DocKind::Audio {
            return Vec::new();
        }
        let mut out = Vec::new();
        let has_duration = doc.media_meta.duration_secs.unwrap_or(0) > 0;
        let has_size = doc.media_meta.file_size_bytes.unwrap_or(0) > 0;
        if !has_duration && !has_size {
            push_doc(
                &mut out,
                &doc.doc_id,
                "low_quality",
                true,
                json!({"rule": "audio.missing_media_meta"}),
            );
        }
        out
    }
}

/// 消息 / 文章 / 文本帖适配器：正文与标题都为空（或单字符噪声）时判低质。
pub struct PostAnnotator;

impl Annotator for PostAnnotator {
    fn id(&self) -> &'static str {
        "post"
    }
    fn version(&self) -> &'static str {
        DOC_RULES_VERSION
    }
    fn keys(&self) -> &'static [&'static str] {
        &["low_quality"]
    }
    fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation> {
        let doc = ctx.doc;
        if !matches!(doc.doc_kind, DocKind::Post | DocKind::Article) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let text = format!("{} {}", doc.title.trim(), doc.body.trim());
        if text.trim().chars().count() < 2 {
            push_doc(
                &mut out,
                &doc.doc_id,
                "low_quality",
                true,
                json!({"rule": "post.empty_text"}),
            );
        }
        out
    }
}

/// 文件 / 贴纸适配器：既无文件名也无标题 / 正文时判低质。
pub struct FileAnnotator;

impl Annotator for FileAnnotator {
    fn id(&self) -> &'static str {
        "file"
    }
    fn version(&self) -> &'static str {
        DOC_RULES_VERSION
    }
    fn keys(&self) -> &'static [&'static str] {
        &["low_quality"]
    }
    fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation> {
        let doc = ctx.doc;
        if !matches!(doc.doc_kind, DocKind::File | DocKind::Sticker) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let has_name = doc
            .media_meta
            .file_name
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let has_text = !doc.title.trim().is_empty() || !doc.body.trim().is_empty();
        if !has_name && !has_text {
            push_doc(
                &mut out,
                &doc.doc_id,
                "low_quality",
                true,
                json!({"rule": "file.missing_name_and_text"}),
            );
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

/// 内容标注器注册表：编译期静态适配器列表（按 doc_kind 分派由各适配器自行守卫）。
pub struct AnnotatorRegistry {
    annotators: Vec<&'static dyn Annotator>,
}

impl AnnotatorRegistry {
    pub fn default_registry() -> Self {
        Self {
            annotators: vec![
                &SafetyAnnotator,
                &VideoQualityAnnotator,
                &PhotoAnnotator,
                &AudioAnnotator,
                &PostAnnotator,
                &FileAnnotator,
                &RelationAnnotator,
            ],
        }
    }

    pub fn annotate(&self, ctx: &AnnotationContext<'_>) -> Vec<Annotation> {
        let mut out = Vec::new();
        for annotator in &self.annotators {
            out.extend(annotator.annotate(ctx));
        }
        out
    }

    pub fn annotators(&self) -> &[&'static dyn Annotator] {
        &self.annotators
    }
}

/// 对单条内容运行全部已注册规则标注器（顺序即徽章投影顺序）。
pub fn annotate_document(doc: &IndexedDocument, duplicate: bool) -> Vec<Annotation> {
    let ctx = AnnotationContext { doc, duplicate };
    AnnotatorRegistry::default_registry().annotate(&ctx)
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

fn review_source(source: &str) -> AnnotationSource {
    let s = source.trim().to_ascii_lowercase();
    if s.contains("admin") || s.contains("human") || s.contains("manual") {
        AnnotationSource::Human
    } else if s.contains("ai") || s.contains("model") || s.contains("llm") {
        AnnotationSource::Model
    } else {
        AnnotationSource::Rule
    }
}

fn push_ai_flags(
    out: &mut Vec<Annotation>,
    subject_id: &str,
    result: &Value,
    rule: &str,
    source: AnnotationSource,
) {
    let bool_flag = |k: &str| result.get(k).and_then(Value::as_bool);
    let mut push_bool = |key: &str, flag: &str, if_true_only: bool| {
        if let Some(v) = bool_flag(flag) {
            if v || !if_true_only {
                push_peer(
                    out,
                    subject_id,
                    key,
                    v,
                    source,
                    json!({"rule": rule, "flag": flag}),
                );
            }
        }
    };
    // 规则/模型只写命中的真值；人工结论显式写 true/false，用于覆盖 AI 结论。
    let only_true = source != AnnotationSource::Human;
    push_bool("gambling", "is_gambling", only_true);
    push_bool("fraud", "is_fraud", only_true);
    push_bool("illegal", "is_other_illegal", only_true);
    push_bool("adult", "adult_content", only_true);
    // 涉未成年为硬红线，只接受规则 / 模型来源；人工不得改写。
    if source != AnnotationSource::Human
        && result
            .get("minor_risk")
            .and_then(Value::as_str)
            .is_some_and(|s| s.eq_ignore_ascii_case("likely"))
    {
        push_peer(
            out,
            subject_id,
            "csam_suspect",
            true,
            source,
            json!({"rule": rule, "flag": "minor_risk", "value": "likely"}),
        );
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
            push_peer(&mut out, &subject_id, "adult", true, AnnotationSource::Rule, json!({"rule": "peer.is_nsfw"}));
        }
        if p.impersonation_risk {
            push_peer(
                &mut out,
                &subject_id,
                "impersonation",
                true,
                AnnotationSource::Rule,
                json!({"rule": "peer.impersonation_risk"}),
            );
        }
        match QualityTier::of(p.quality_score) {
            QualityTier::Invalid => {
                push_peer(
                    &mut out,
                    &subject_id,
                    "invalid",
                    true,
                    AnnotationSource::Rule,
                    json!({"rule": "peer.quality_score", "tier": "invalid"}),
                );
            }
            QualityTier::Low => {
                push_peer(
                    &mut out,
                    &subject_id,
                    "low_quality",
                    true,
                    AnnotationSource::Rule,
                    json!({"rule": "peer.quality_score", "tier": "low"}),
                );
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
                true,
                review_source(&r.source),
                json!({"rule": "peer_review.reason_code", "reason_code": r.reason_code.trim(), "source": r.source}),
            );
        }
    }
    if let Some(a) = admission {
        push_ai_flags(&mut out, &subject_id, &a.ai_result, "admission.ai_result", AnnotationSource::Model);
        push_ai_flags(&mut out, &subject_id, &a.human_result, "admission.human_result", AnnotationSource::Human);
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
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: 0xabc,
            status: "indexed".into(),
            gate_reason: String::new(),
            published_at: Utc::now(),
            indexed_at: Utc::now(),
        }
    }

    #[test]
    fn document_annotations_cover_judgments_not_facts() {
        let mut doc = sample_doc(DocKind::Video, "普通资源分享");
        doc.gate_reason = "gambling".into();
        doc.is_nsfw = true;
        let anns = annotate_document(&doc, true);
        let keys: Vec<&str> = anns.iter().map(|a| a.key.as_str()).collect();
        for expected in ["adult", "gambling", "duplicate", "content_cluster_id"] {
            assert!(keys.contains(&expected), "missing {expected}: {keys:?}");
        }
        for fact in ["doc_kind", "media_kind", "published_at", "has_media", "media_codes", "source_peer_id"] {
            assert!(!keys.contains(&fact), "facts must not be persisted as annotations: {fact}");
        }
        assert!(anns.iter().all(|a| a.source == AnnotationSource::Rule && a.source_version == DOC_RULES_VERSION));
        assert!(anns.iter().all(|a| !a.evidence.as_object().map(|o| o.is_empty()).unwrap_or(true)));
    }

    #[test]
    fn video_only_marks_do_not_leak_to_other_kinds() {
        let photo = sample_doc(DocKind::Photo, "好看的图片");
        let anns = annotate_document(&photo, false);
        assert!(anns.iter().all(|a| a.key != "lure" && a.key != "short_preview"));
    }

    #[test]
    fn content_kind_adapters_run_for_their_own_kind() {
        let mut photo = sample_doc(DocKind::Photo, "");
        photo.title = String::new();
        let anns = annotate_document(&photo, false);
        assert!(anns.iter().any(|a| a.key == "low_quality" && a.evidence["rule"] == "photo.missing_media_meta"));

        let mut audio = sample_doc(DocKind::Audio, "");
        audio.title = String::new();
        let anns = annotate_document(&audio, false);
        assert!(anns.iter().any(|a| a.key == "low_quality" && a.evidence["rule"] == "audio.missing_media_meta"));

        let mut post = sample_doc(DocKind::Post, "");
        post.title = String::new();
        let anns = annotate_document(&post, false);
        assert!(anns.iter().any(|a| a.key == "low_quality" && a.evidence["rule"] == "post.empty_text"));

        let mut file = sample_doc(DocKind::File, "");
        file.title = String::new();
        let anns = annotate_document(&file, false);
        assert!(anns.iter().any(|a| a.key == "low_quality" && a.evidence["rule"] == "file.missing_name_and_text"));
    }

    #[test]
    fn peer_annotations_map_review_and_ai_flags_with_sources() {
        let review = PeerReview {
            peer_id: -1001,
            verdict: "reject".into(),
            reason_code: "gambling".into(),
            source: "admin".into(),
            note: String::new(),
            reviewed_at: Utc::now(),
        };
        let anns = annotate_peer(None, Some(&review), None);
        let g = anns.iter().find(|a| a.key == "gambling").expect("gambling annotation");
        assert_eq!(g.source, AnnotationSource::Human, "admin review is human source");
        assert!(anns.iter().all(|a| a.subject_id == "-1001"));
    }

    #[test]
    fn human_result_overrides_ai_and_sources_are_distinct() {
        let mut admission = AdmissionReview {
            id: 1,
            chat_id: -1002,
            kind: "channel".into(),
            origin: "user_submit".into(),
            submitted_by: 1,
            flow_status: "pending_review".into(),
            bot_admin: true,
            ai_result: json!({"is_gambling": true, "adult_content": true}),
            human_result: json!({"is_gambling": false, "adult_content": true}),
            ..Default::default()
        };
        let anns = annotate_peer(None, None, Some(&admission));
        let gambling = anns.iter().find(|a| a.key == "gambling").expect("gambling");
        assert_eq!(gambling.source, AnnotationSource::Human);
        assert!(!gambling.value.is_truthy(), "human false must override AI true");
        let adult = anns.iter().find(|a| a.key == "adult").expect("adult");
        assert_eq!(adult.source, AnnotationSource::Human);
        assert!(adult.value.is_truthy());
        // AI 的其它命中（人类未填）保留 model 来源。
        admission.human_result = json!({});
        let anns = annotate_peer(None, None, Some(&admission));
        let adult = anns.iter().find(|a| a.key == "adult").expect("adult");
        assert_eq!(adult.source, AnnotationSource::Model);
    }
}
