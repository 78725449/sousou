//! 统一「标记」推导（唯一实现）：主体（频道/群组）与内容共用同一套结构。
//!
//! 前端只渲染 `marks`，不再各自拼字符串。所有标记都来自真实数据：
//! - 主体：is_nsfw / impersonation_risk / quality_score / peer_reviews.reason_code /
//!   admission_reviews.ai_result / human_result
//! - 内容：is_nsfw / gate_reason 门禁原因 / 通用文本风险（网赌、诈骗、关键词堆砌）/
//!   simhash 跨频道重复 / 视频垂类质量评估（诱饵短片、短视频预览，仅 Video）

use crate::keywords::{self, FRAUD_THRESHOLD, GAMBLING_THRESHOLD};
use crate::quality::{is_keyword_stuffed, QualityTier};
use crate::video_vertical::evaluate_video_quality;
use sousou_core::{AdmissionReview, DocKind, IndexedDocument, PeerReview, TgPeer};
use serde_json::{json, Value};

fn mark(key: &str, emoji: &str, label: &str) -> Value {
    json!({ "key": key, "emoji": emoji, "label": label })
}

fn push_unique(out: &mut Vec<Value>, key: &str, emoji: &str, label: &str) {
    if out.iter().any(|m| m.get("key").and_then(Value::as_str) == Some(key)) {
        return;
    }
    out.push(mark(key, emoji, label));
}

/// `peer_reviews.reason_code` → 标记。未知/空/`admin` 不产出标记。
fn push_reason_mark(out: &mut Vec<Value>, code: &str) {
    let code = code.trim().to_ascii_lowercase();
    let (key, emoji, label) = match code.as_str() {
        "gambling" | "ai_gambling" => ("gambling", "🎰", "网赌"),
        "fraud" | "ai_fraud" => ("fraud", "💸", "诈骗·洗钱"),
        "csam" | "csam_suspect" => ("csam", "⛔", "涉未成年"),
        "ai_illegal" | "policy" => ("illegal", "🚫", "违法"),
        "off_language" => ("off_language", "🌐", "非中文"),
        "too_small" => ("too_small", "📏", "规模太小"),
        "spam_directory" => ("spam_directory", "🧭", "导航刷量"),
        "duplicate" => ("duplicate", "♻️", "重复"),
        "pure_ad" => ("pure_ad", "📢", "纯广告号"),
        "keyword_stuffing" => ("keyword_stuffing", "🔑", "关键词堆砌"),
        "needs_human" => ("needs_human", "🤔", "需人工判断"),
        _ => return,
    };
    push_unique(out, key, emoji, label);
}

/// AI 初筛 / 人工结论里的布尔标签 → 标记。
fn push_ai_marks(out: &mut Vec<Value>, v: &Value) {
    let flag = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
    if flag("is_gambling") {
        push_unique(out, "gambling", "🎰", "网赌");
    }
    if flag("is_fraud") {
        push_unique(out, "fraud", "💸", "诈骗·洗钱");
    }
    if flag("is_other_illegal") {
        push_unique(out, "illegal", "🚫", "违法");
    }
    if v.get("minor_risk").and_then(Value::as_str).map(|s| s.eq_ignore_ascii_case("likely")).unwrap_or(false) {
        push_unique(out, "csam", "⛔", "涉未成年");
    }
    if flag("adult_content") {
        push_unique(out, "adult", "🔞", "成人");
    }
}

/// 频道/群组主体标记。已通过与未通过的行都产出（未通过的行带拒绝原因类标记）。
pub fn peer_marks(
    peer: Option<&TgPeer>,
    review: Option<&PeerReview>,
    admission: Option<&AdmissionReview>,
) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    if let Some(p) = peer {
        if p.is_nsfw {
            push_unique(&mut out, "adult", "🔞", "成人");
        }
        if p.impersonation_risk {
            push_unique(&mut out, "impersonation", "🎭", "高仿");
        }
        match QualityTier::of(p.quality_score) {
            QualityTier::Invalid => push_unique(&mut out, "invalid", "🚫", "无效"),
            QualityTier::Low => push_unique(&mut out, "low_quality", "⚠️", "低质"),
            _ => {}
        }
    }
    if let Some(r) = review {
        push_reason_mark(&mut out, &r.reason_code);
    }
    if let Some(a) = admission {
        push_ai_marks(&mut out, &a.ai_result);
        push_ai_marks(&mut out, &a.human_result);
    }
    out
}

/// 内容标记：由统一适配器按 `DocKind` 分派；所有标记都来自真实数据/规则产出。
/// - 通用：成人 / 跨频道重复 / 门禁原因 / 风险文本（网赌、诈骗、关键词堆砌）
/// - 视频：诱饵短片、短视频预览（视频垂类适配器，仅 `DocKind::Video`）
/// - 其他内容（消息/图片/音乐/文件/文章/贴纸）：通用风险文本 + 门禁原因
/// `duplicate` 由调用方按 simhash 跨频道重复（>=3 个频道）判定后传入。
pub fn document_marks(doc: &IndexedDocument, duplicate: bool) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    if doc.is_nsfw {
        push_unique(&mut out, "adult", "🔞", "成人");
    }
    push_gate_marks(&mut out, &doc.gate_reason);

    match doc.doc_kind {
        DocKind::Channel | DocKind::Group | DocKind::Bot => {}
        DocKind::Video => {
            push_content_risk_marks(&mut out, doc);
            push_video_marks(&mut out, doc);
        }
        DocKind::Post
        | DocKind::Article
        | DocKind::Photo
        | DocKind::Audio
        | DocKind::File
        | DocKind::Sticker => {
            push_content_risk_marks(&mut out, doc);
        }
    }

    if duplicate {
        push_unique(&mut out, "duplicate", "♻️", "重复");
    }
    out
}

/// `indexed_documents.gate_reason` → 标记。后台内容索引/榜单渲染的唯一来源。
fn push_gate_marks(out: &mut Vec<Value>, code: &str) {
    match code.trim().to_ascii_lowercase().as_str() {
        "safety_redline" => push_unique(out, "safety_redline", "⛔", "安全红线"),
        "csam" | "csam_suspect" => push_unique(out, "csam", "⛔", "涉未成年"),
        "gambling" | "ai_gambling" => push_unique(out, "gambling", "🎰", "网赌"),
        "fraud" | "ai_fraud" => push_unique(out, "fraud", "💸", "诈骗·洗钱"),
        "keyword_stuffing" => push_unique(out, "keyword_stuffing", "🔑", "关键词堆砌"),
        "low_value_noise" => push_unique(out, "low_quality", "⚠️", "低质"),
        "lure_ad" | "promotion" | "cross_posted_ad" => {
            push_unique(out, "ad", "📢", "违规广告")
        }
        "policy" | "ai_illegal" => push_unique(out, "illegal", "🚫", "违法"),
        _ => {}
    }
}

/// 非卡片内容的通用文本风险标记；与 `ValueGate` 共用同一套 `keywords` 评分阈值。
fn push_content_risk_marks(out: &mut Vec<Value>, doc: &IndexedDocument) {
    let text = format!("{} {}", doc.title, doc.body);
    if keywords::gambling_score(&text) >= GAMBLING_THRESHOLD {
        push_unique(out, "gambling", "🎰", "网赌");
    }
    if keywords::fraud_hits(&text) >= FRAUD_THRESHOLD {
        push_unique(out, "fraud", "💸", "诈骗·洗钱");
    }
    if is_keyword_stuffed(&doc.body) || is_keyword_stuffed(&text) {
        push_unique(out, "keyword_stuffing", "🔑", "关键词堆砌");
    }
}

/// 视频垂类适配器：仅对视频内容执行旧垂类质量评估（诱饵短片 / 短视频预览）。
fn push_video_marks(out: &mut Vec<Value>, doc: &IndexedDocument) {
    let vq = evaluate_video_quality(doc.doc_kind, &doc.title, &doc.body, &doc.media_meta);
    if vq.is_bait_clip {
        push_unique(out, "bait_clip", "🎣", "诱饵短片");
    }
    if vq.is_short_preview {
        push_unique(out, "short_preview", "⏱", "短视频预览");
    }
}
