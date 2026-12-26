//! Ranking read projections shared by the ranking query action and tests.

use serde_json::Value;
use sousou_core::*;

use crate::context::CapabilityContext;

pub fn ordered_ranking_defs(defs: &[RankingDef]) -> Vec<RankingDef> {
    const ORDER: [&str; 4] = ["newcomer", "channel", "group", "video"];
    ORDER
        .iter()
        .filter_map(|key| defs.iter().find(|d| d.enabled && d.key == *key).cloned())
        .collect()
}

pub(crate) fn rank_item_title(it: &serde_json::Value) -> String {
    it.get("title")
        .and_then(|v| v.as_str())
        .or_else(|| it.get("username").and_then(|v| v.as_str()))
        .unwrap_or("")
        .trim()
        .to_string()
}

pub(crate) fn rank_item_sub(it: &serde_json::Value, def_key: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    if def_key == "video" {
        if let Some(t) = it.get("source_peer_title").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(format!("来源 {}", t));
        } else if let Some(u) = it.get("source_peer_username").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(format!("来源 @{}", u.trim_start_matches('@')));
        }
        let views = it.get("views").and_then(|v| v.as_i64()).or_else(|| it.get("avg_views").and_then(|v| v.as_i64()));
        if let Some(v) = views { parts.push(format!("{} 次观看", v)); }
        if let Some(t) = it.get("duration").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            parts.push(t.to_string());
        }
    } else {
        if let Some(u) = it.get("username").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(format!("@{}", u.trim_start_matches('@')));
        }
        if let Some(m) = it.get("member_count").and_then(|v| v.as_i64()) {
            parts.push(format!("{} 人", m));
        }
        if let Some(g) = it.get("grade").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            parts.push(format!("评级 {}", g));
        }
    }
    parts.join(" · ")
}

fn rank_heading(defs: &[RankingDef], board: &str, sub: &str) -> String {
    let base = defs.iter().find(|d| d.key == board).map(|d| d.title.clone()).unwrap_or_else(|| match board {
        "newcomer" => "新秀榜".to_string(),
        "channel" => "频道榜".to_string(),
        "group" => "群组榜".to_string(),
        "video" => "内容榜".to_string(),
        _ => "榜单".to_string(),
    });
    if board == "video" && sub != "all" {
        format!("{} · {}", base, match sub { "video" => "视频", "photo" => "图片", "music" => "音乐", "message" => "消息", "file" => "文件", _ => sub })
    } else { base }
}

fn item_timestamp(it: &Value, board: &str) -> i64 {
    let keys: &[&str] = match board {
        "video" => &["published_at"],
        "newcomer" => &["first_indexed_at", "activity_at"],
        _ => &["activity_at", "first_indexed_at", "published_at"],
    };
    for key in keys {
        if let Some(ts) = it.get(*key).and_then(|v| v.as_str())
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.timestamp())
        { return ts; }
    }
    0
}

pub(crate) async fn ranking_text(
    ctx: &dyn CapabilityContext,
    board: &str,
    sub: &str,
    sort: &str,
    minor: bool,
    page: usize,
) -> (String, bool) {
    let defs = ctx.engine().storage.list_ranking_defs().await.unwrap_or_default();
    let mut items: Vec<Value> = if board == "video" {
        build_content_boards(ctx.engine().storage.as_ref()).await
            .get(sub).and_then(|v| v.as_array().cloned()).unwrap_or_default()
    } else {
        ctx.engine().storage.get_ranking_snapshot(board).await.ok().flatten()
            .and_then(|s| s.items.as_array().cloned()).unwrap_or_default()
    };
    if minor {
        items.retain(|it| !it.get("is_nsfw").and_then(|v| v.as_bool()).unwrap_or(false));
    }
    if sort == "new" {
        if board == "video" {
            sort_content_items(&mut items, "new");
        } else {
            items.sort_by(|a, b| item_timestamp(b, board).cmp(&item_timestamp(a, board)));
        }
    }
    let total_pages = items.len().div_ceil(10).max(1);
    let page = page.clamp(1, total_pages);
    let start = (page - 1) * 10;
    let heading = rank_heading(&defs, board, sub);
    let mut title = format!("<b>{}</b>", crate::view_support::html_escape(&heading));
    if total_pages > 1 { title.push_str(&format!("\n<i>第 {}/{} 页</i>", page, total_pages)); }
    let entries: Vec<String> = items.iter().skip(start).take(10).enumerate().map(|(offset, it)| {
        let rank_no = start + offset + 1;
        let name = rank_item_title(it);
        let name = if name.is_empty() { format!("条目 {}", rank_no) } else { name };
        let sub = rank_item_sub(it, if board == "video" { "video" } else { board });
        let mut value = format!("{}. <b>{}</b>", rank_no, crate::view_support::html_escape(&name));
        if !sub.is_empty() { value.push_str(&format!("\n   <i>{}</i>", crate::view_support::html_escape(&sub))); }
        value
    }).collect();
    let entries = if entries.is_empty() { "暂无达标榜单数据".to_string() } else { entries.join("\n") };
    (format!("{}\n\n{}", title, entries), page < total_pages)
}
