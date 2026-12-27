//! 互推落地页结果视图（`render_interpush_landing`）。

use sousou_core::view::{ButtonSpec, PageView};
use sousou_core::TrafficToken;

use crate::view_support::truncate_chars;
use crate::view_support::{escape_html, format_count};
use crate::view_support::view;



/// 互推承接落地卡：只消费 `traffic_tokens` 的数据，不单独维护计数；
/// CTA 的 URL 由交付层统一换成新的 traffic token。
pub(crate) fn render_interpush_landing(token: &TrafficToken) -> PageView {
    let meta = &token.meta;
    let get = |k: &str| meta.get(k).and_then(|v| v.as_str()).unwrap_or("");
    let title = {
        let v = get("title");
        if v.is_empty() { "推荐频道/群组" } else { v }
    };
    let kind = get("kind");
    let members = meta
        .get("member_count")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let category = get("category");
    let social = get("social_proof");
    let source = get("source_title");
    let target_url = if !token.target_url.trim().is_empty() {
        token.target_url.trim()
    } else {
        get("target_url")
    };
    let kind_label = if kind == "group" { "👥 群组" } else { "📢 频道" };
    let mut html = String::new();
    if !source.is_empty() {
        html.push_str(&format!("来自 <i>{}</i>\n\n", escape_html(source)));
    }
    html.push_str("🤝 <b>为你推荐</b>\n\n");
    html.push_str(&format!("<b>{}</b>\n{}", escape_html(title), kind_label));
    if members > 0 {
        html.push_str(&format!(" · {} 人", format_count(members)));
    }
    if !category.is_empty() {
        html.push_str(&format!(" · {}", escape_html(category)));
    }
    if !social.is_empty() {
        html.push_str(&format!("\n🔥 {}", escape_html(social)));
    } else {
        html.push_str("\n🔥 已有用户从这里进入");
    }
    html.push_str("\n\n👇 点击标题或下方按钮一键进入");
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    if !target_url.is_empty() {
        if let Ok(url) = url::Url::parse(target_url) {
            rows.push(vec![ButtonSpec::url(
                format!("👉 进入「{}」", truncate_chars(title, 20)),
                url.to_string(),
            )]);
        }
    }
    view(html, rows)
}
