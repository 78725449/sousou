//! 统一「徽章」投影（BadgeProjector）：只从持久化的 active 标注派生，不做读时规则推导。
//! 规则 / AI / 人工结论先写入 annotations（经 Annotator / 审核适配器），这里只负责 UI 徽章形状。

use serde_json::{json, Value};
use sousou_core::Annotation;

fn badge_style(key: &str) -> Option<(&'static str, &'static str)> {
    Some(match key {
        "adult" => ("🔞", "成人"),
        "impersonation" => ("🎭", "高仿"),
        "invalid" => ("🚫", "无效"),
        "low_quality" => ("⚠️", "低质"),
        "gambling" => ("🎰", "网赌"),
        "fraud" => ("💸", "诈骗·洗钱"),
        "csam_suspect" => ("⛔", "涉未成年"),
        "illegal" => ("🚫", "违法"),
        "off_language" => ("🌐", "非中文"),
        "too_small" => ("📏", "规模太小"),
        "spam_directory" => ("🧭", "导航刷量"),
        "duplicate" => ("♻️", "重复"),
        "pure_ad" => ("📢", "纯广告号"),
        "keyword_stuffing" => ("🔑", "关键词堆砌"),
        "needs_human" => ("🤔", "需人工判断"),
        "safety_redline" => ("⛔", "安全红线"),
        "ad" => ("📢", "违规广告"),
        "lure" => ("🎣", "诱饵短片"),
        "short_preview" => ("⏱", "短视频预览"),
        _ => return None,
    })
}

fn badge(key: &str, emoji: &str, label: &str) -> Value {
    json!({ "key": key, "emoji": emoji, "label": label })
}

/// 从 active 标注投影徽章（仅展示用 key；按标注顺序、按 key 去重）。
pub fn badges_from_annotations(annotations: &[Annotation]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for a in annotations {
        if !a.is_active() || !a.value.is_truthy() {
            continue;
        }
        let Some((emoji, label)) = badge_style(&a.key) else {
            continue;
        };
        let out_key = if a.key == "csam_suspect" { "csam" } else { a.key.as_str() };
        if out
            .iter()
            .any(|m| m.get("key").and_then(Value::as_str) == Some(out_key))
        {
            continue;
        }
        out.push(badge(out_key, emoji, label));
    }
    out
}
