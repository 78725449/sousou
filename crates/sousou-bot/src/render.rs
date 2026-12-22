use sha2::{Digest, Sha256};
use sousou_core::*;
use crate::page_view::{ButtonSpec, PageView};
use std::collections::HashMap;
use url::Url;

/// Deterministic short token for a query, so pagination `callback_data` and `/start`
/// deep-link payloads stay within Telegram's 64-byte limits. The token -> query mapping
/// lives in storage (Redis in production), so buttons keep working across restarts.
pub fn query_token(query: &str) -> String {
    let mut h = Sha256::new();
    h.update(query.trim().as_bytes());
    hex::encode(&h.finalize()[..5]) // 10 hex chars
}

pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Where a result page is shown. Groups get a compact page: fewer controls, same results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageContext {
    Private,
    Group,
}

/// Leading decoration that crawled post titles are full of ("| ● ◆ 🔥🔥 ...").
fn is_decoration(c: char) -> bool {
    let cp = c as u32;
    c.is_whitespace()
        || "|｜●◆◇•·・-—–_#>»*~=+:：,，.。!！/\\".contains(c)
        || (0x2190..=0x2BFF).contains(&cp) // arrows, shapes, dingbats
        || (0x1F000..=0x1FAFF).contains(&cp) // emoji
        || cp == 0xFE0F
        || cp == 0x200D
}

/// Turns a raw (often first-line-of-post) title into something readable: drops leading
/// decoration and #hashtags, collapses whitespace, and truncates on a character boundary.
pub fn clean_title(raw: &str, fallback: &str, max_chars: usize) -> String {
    let words: Vec<&str> = raw.split_whitespace().filter(|w| !w.starts_with('#')).collect();
    let joined = words.join(" ");
    let trimmed = joined.trim_start_matches(is_decoration).trim_end_matches(|c: char| c.is_whitespace() || "|｜●◆•·-—".contains(c));
    let base = if trimmed.chars().filter(|c| c.is_alphanumeric()).count() < 2 { fallback.trim() } else { trimmed };
    truncate(base, max_chars)
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// 1234 -> "1234", 65_432 -> "6.5万", 210_000_000 -> "2.1亿".
pub fn format_count(n: i64) -> String {
    if n >= 100_000_000 {
        format!("{:.1}亿", n as f64 / 100_000_000.0).replace(".0亿", "亿")
    } else if n >= 10_000 {
        format!("{:.1}万", n as f64 / 10_000.0).replace(".0万", "万")
    } else {
        n.to_string()
    }
}

fn relative_age(ts: chrono::DateTime<chrono::Utc>) -> Option<String> {
    let mins = (chrono::Utc::now() - ts).num_minutes();
    if mins < 0 {
        return None;
    }
    Some(match mins {
        0..=59 => "刚刚".into(),
        60..=1439 => format!("{}小时前", mins / 60),
        1440..=43_199 => format!("{}天前", mins / 1440),
        43_200..=525_599 => format!("{}个月前", mins / 43_200),
        _ => format!("{}年前", mins / 525_600),
    })
}

fn kind_label(kind: DocKind) -> (&'static str, &'static str) {
    match kind {
        DocKind::Channel => ("📢", "频道"),
        DocKind::Group => ("👥", "群组"),
        DocKind::Video => ("🎬", "视频"),
        DocKind::File => ("📁", "文件"),
        DocKind::Audio => ("🎵", "音频"),
        DocKind::Photo => ("🖼", "图片"),
        DocKind::Article => ("📰", "文章"),
        DocKind::Post => ("📄", "帖子"),
        DocKind::Bot => ("🤖", "机器人"),
        DocKind::Sticker => ("🏷", "贴纸"),
    }
}

/// 来源名（频道名/群组名）：有公开用户名时是可点链接（t.me 原生打开频道/群组），否则纯文本。
fn source_link(hit: &RankedHit) -> String {
    let d = &hit.document;
    let name = if d.peer_title.trim().is_empty() {
        d.peer_username.clone().unwrap_or_default()
    } else {
        d.peer_title.clone()
    };
    if name.trim().is_empty() {
        return "未知来源".to_string();
    }
    match d.peer_username.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        Some(u) => format!(
            "<a href=\"https://t.me/{}\">{}</a>",
            escape_html(u.trim_start_matches('@')),
            escape_html(&name)
        ),
        None => escape_html(&name),
    }
}

/// The grey second line under each result: what it is, where it is from, how big.
fn meta_line(hit: &RankedHit) -> String {
    let d = &hit.document;
    let (icon, label) = kind_label(d.doc_kind);
    let mut parts: Vec<String> = Vec::new();
    match d.doc_kind {
        DocKind::Channel | DocKind::Group => {
            parts.push(label.to_string());
            if hit.peer_member_count > 0 {
                parts.push(format!("{}人", format_count(hit.peer_member_count as i64)));
            }
            if let Some(u) = &d.peer_username {
                parts.push(format!("@{u}"));
            }
        }
        DocKind::Video => {
            if let Some(dur) = d.media_meta.human_duration() {
                // "01:59:00" -> "1:59:00", "00:38" -> "0:38"
                let dur = if dur.len() > 4 && dur.starts_with('0') { dur[1..].to_string() } else { dur };
                parts.push(dur);
            }
            if let Some(sz) = d.media_meta.human_size() {
                parts.push(sz);
            }
            if d.media_meta.is_hd_or_4k() {
                parts.push("1080P+".into());
            }
            if d.media_meta.has_chinese_sub {
                parts.push("中字".into());
            }
        }
        _ => {
            if d.views > 0 {
                parts.push(format!("{}次浏览", format_count(d.views as i64)));
            }
            if let Some(age) = relative_age(d.published_at) {
                parts.push(age);
            }
        }
    }
    if hit.folded_similar_count > 0 {
        parts.push(format!("{} 个同源已合并", hit.folded_similar_count));
    }
    let mut line = format!("{icon} {}", escape_html(&parts.join(" · ")));
    if hit.impersonation_warning {
        line.push_str(" · ⚠️ <b>疑似高仿</b>");
    }
    if hit.is_short_preview_clip {
        line.push_str(" · 预览片");
    }
    line
}

/// 搜索页每条结果/广告的唯一跳转 URL（由 TrafficLinkBuilder 签发，渲染层不自行拼 token）。
#[derive(Debug, Default, Clone)]
pub struct SearchTrackedLinks {
    /// Bot 渲染用 URL（有 PUBLIC_BASE_URL 时为 `/r/{token}`，否则退回目标 URL）。
    pub ranked_ads: HashMap<i64, String>,
    pub campaigns: HashMap<i64, String>,
    /// MiniApp 使用的令牌映射（不依赖 PUBLIC_BASE_URL，走 `/api/traffic/open` 精确归因）。
    pub ranked_ad_tokens: HashMap<i64, String>,
    pub campaign_tokens: HashMap<i64, String>,
}

/// 为本次搜索结果页签发点击令牌；同一 search_task 下每条结果/广告各一枚，同任务重渲染可复用。
pub async fn build_search_tracked_links(
    resp: &SearchResponse,
    req: &SearchRequest,
    actor: &ActorContext,
    base_trace: &TrafficRef,
    builder: &TrafficLinkBuilder<'_>,
) -> SearchTrackedLinks {
    let mut out = SearchTrackedLinks::default();
    if !builder.is_live() {
        return out;
    }
    let query_norm = normalize_keyword(&req.raw_query);
    let origin = builder.public_origin();
    for ad in &resp.ranked_ads {
        let mut trace = base_trace.clone();
        trace.order_id = Some(ad.order_id);
        trace.campaign_id = None;
        let Ok(token) = builder
            .mint_token(
                actor,
                &trace,
                TrafficPurpose::AdClick,
                "ad_order",
                &ad.order_id.to_string(),
                &ad.target_url,
                actor.entry_kind,
                serde_json::json!({
                    "placement": AD_KIND_KEYWORD_RANK,
                    "rank": ad.rank,
                    "query_norm": query_norm,
                    "keyword_norm": if ad.keyword_norm.is_empty() { query_norm.clone() } else { ad.keyword_norm.clone() },
                }),
            )
            .await
        else {
            continue;
        };
        out.ranked_ad_tokens.insert(ad.order_id, token.token.clone());
        out.ranked_ads.insert(
            ad.order_id,
            match &origin {
                Some(origin) => format!("{origin}/r/{}", token.token),
                None => ad.target_url.clone(),
            },
        );
    }
    for (placement, ad) in [
        ("search_top", resp.top_ad.as_ref()),
        ("button_sponsor", resp.button_sponsor.as_ref()),
    ] {
        let Some(ad) = ad else { continue };
        let mut trace = base_trace.clone();
        trace.campaign_id = Some(ad.campaign_id);
        let Ok(token) = builder
            .mint_token(
                actor,
                &trace,
                TrafficPurpose::AdClick,
                "ad_campaign",
                &ad.campaign_id.to_string(),
                &ad.target_url,
                actor.entry_kind,
                serde_json::json!({
                    "placement": placement,
                    "query_norm": query_norm,
                }),
            )
            .await
        else {
            continue;
        };
        out.campaign_tokens.insert(ad.campaign_id, token.token.clone());
        out.campaigns.insert(
            ad.campaign_id,
            match &origin {
                Some(origin) => format!("{origin}/r/{}", token.token),
                None => ad.target_url.clone(),
            },
        );
    }
    out
}

/// 搜索页回调 `s:<qid>:<cat>:<vsub>:<sort>:<cursor>:<kind>:<minor>` 的唯一解析器
/// （真实 Bot 翻页/筛选与后台编排搜索回调预览共用）。`cursor` 为空表示从第一页开始。
pub(crate) struct SearchCallbackData<'a> {
    pub qid: &'a str,
    pub cat: &'a str,
    pub vsub: &'a str,
    pub sort: &'a str,
    pub cursor: Option<&'a str>,
    pub kind: &'a str,
    pub minor: bool,
}

pub(crate) fn parse_search_callback(data: &str) -> Option<SearchCallbackData<'_>> {
    let rest = data.strip_prefix("s:").or_else(|| data.strip_prefix("s|"))?;
    let sep = if data.starts_with("s:") { ':' } else { '|' };
    let mut it = rest.split(sep);
    let qid = it.next().unwrap_or("");
    let cat = it.next().unwrap_or("all");
    let vsub = it.next().unwrap_or("all");
    let sort = it.next().unwrap_or("rel");
    let cursor = it.next().unwrap_or("").trim();
    let cursor = if cursor.is_empty() { None } else { Some(cursor) };
    let kind = it.next().unwrap_or("all");
    let minor = it.next().map(|s| s == "1").unwrap_or(false);
    Some(SearchCallbackData { qid, cat, vsub, sort, cursor, kind, minor })
}

/// Renders one search result page (Telegram HTML) and its inline keyboard.
pub fn render_search_page(
    resp: &SearchResponse,
    req: &SearchRequest,
    qid: &str,
    companion_video_bot: Option<&str>,
    tracked: Option<&SearchTrackedLinks>,
    ctx: PageContext,
) -> PageView {
    let mut html = String::with_capacity(2048);
    let query = escape_html(&truncate(resp.query.trim(), 30));
    let pages = resp.total_pages.max(1);

    if resp.hits.is_empty() && resp.ranked_ads.is_empty() {
        html.push_str(&format!("🔎 <b>{query}</b>\n\n没有找到相关结果。\n"));
        html.push_str("• 换个更短的关键词，或检查拼写是否正确\n");
        if ctx == PageContext::Private {
            html.push_str("• 知道相关频道？发 <code>/submit @频道名</code> 帮我们收录");
        }
    } else {
        html.push_str(&format!("🔎 <b>{query}</b> · 共 {} 个结果", resp.total_candidates));
        if resp.page_number > 1 {
            html.push_str(&format!(" · 第 {}/{pages} 页", resp.page_number));
        }
        html.push('\n');

        if !resp.ranked_ads.is_empty() {
            html.push_str("\n📌 <i>广告</i>\n");
            for (idx, ad) in resp.ranked_ads.iter().enumerate() {
                let href = tracked
                    .and_then(|t| t.ranked_ads.get(&ad.order_id).cloned())
                    .unwrap_or_else(|| ad.target_url.clone());
                html.push_str(&format!(
                    "{}. <a href=\"{}\">{}</a>\n",
                    idx + 1,
                    escape_html(&href),
                    escape_html(&truncate(&ad.title, 40))
                ));
            }
        }

        if let Some(ad) = &resp.top_ad {
            let href = tracked
                .and_then(|t| t.campaigns.get(&ad.campaign_id).cloned())
                .unwrap_or_else(|| ad.target_url.clone());
            html.push_str(&format!(
                "\n📌 <i>广告</i> <a href=\"{}\">{}</a>\n",
                escape_html(&href),
                escape_html(&truncate(&ad.title, 40))
            ));
        }
        html.push('\n');

        if resp.hits.is_empty() {
            html.push_str("暂无自然结果。\n");
        } else {
            let offset = (resp.page_number.saturating_sub(1)) * resp.page_size;
            for (idx, hit) in resp.hits.iter().enumerate() {
                let d = &hit.document;
                let title = clean_title(&d.title, &d.peer_title, 34);
                let href = d.url.clone();
                let source = source_link(hit);
                html.push_str(&format!(
                    "{}. <a href=\"{}\">{}</a>\n    {} · {}\n",
                    offset + idx + 1,
                    escape_html(&href),
                    escape_html(&title),
                    source,
                    meta_line(hit)
                ));
            }
        }
    }

    if req.bot_profile == BotProfileMode::SafeIos && resp.safe_ios_filtered_count > 0 {
        html.push_str(&format!("\n🔒 已隐藏 {} 条成人结果", resp.safe_ios_filtered_count));
        if let Some(sub_bot) = companion_video_bot {
            html.push_str(&format!("，完整结果请到 @{}", escape_html(sub_bot)));
        }
        html.push('\n');
    }

    // ---- keyboard (极搜-style layout) ----
    // Row 1: 8 category buttons (emoji only) → filter results by `facets["kind"]`.
    // Row 2: [综合/最新 toggle] [🔞/🔄 过滤 toggle (minor content)] [‹ 上一页] [下一页(如有)] [🏠 返回首页].
    let kind_code = req.kind_filter().map(|k| k.as_str()).unwrap_or("all");
    let sort_code = req.sort_mode.code();
    let minor_code = if req.minor_filter { "1" } else { "0" };
    let vsub_code = req.video_filter.code();
    let mark = |on: bool, label: &str| if on { format!("✓{label}") } else { label.to_string() };
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    // 新查询/切换分类/排序/过滤一律从第一页开始（空游标）；翻页只携带服务端签发的游标。
    let cb = |kind: &str, vsub: &str, sort: &str, minor: &str| {
        format!("s:{qid}:all:{vsub}:{sort}::{kind}:{minor}")
    };
    let cb_cursor = |kind: &str, vsub: &str, sort: &str, cursor: &str, minor: &str| {
        format!("s:{qid}:all:{vsub}:{sort}:{cursor}:{kind}:{minor}")
    };

    const CATEGORY_BUTTONS: &[(&str, &str)] = &[
        ("channel", "📢"),
        ("group", "👥"),
        ("video", "🎬"),
        ("photo", "🖼"),
        ("audio", "🎧"),
        ("post", "💬"),
        ("bot", "🤖"),
        ("file", "📁"),
    ];
    // No results at all: category row is noise. Inside a category, keep it to switch back.
    if !(resp.hits.is_empty() && kind_code == "all") {
        rows.push(
            CATEGORY_BUTTONS
                .iter()
                .map(|(code, emoji)| {
                    let on = kind_code == *code;
                    let next = if on { "all" } else { *code };
                    ButtonSpec::callback(
                        mark(on, emoji),
                        cb(next, "all", sort_code, minor_code),
                    )
                })
                .collect(),
        );
    }

    // Video profile quick filters stay under the 视频 category only.
    if ctx == PageContext::Private && kind_code == "video" {
        let vfilters = sousou_algo::vertical::current().quick_filters();
        if !vfilters.is_empty() {
            rows.push(
                vfilters
                    .iter()
                    .map(|(vc, label)| {
                        let on = *vc == vsub_code;
                        let next = if on { "all" } else { *vc };
                        ButtonSpec::callback(
                            mark(on, label),
                            cb("video", next, sort_code, minor_code),
                        )
                    })
                    .collect(),
            );
        }
    }

    if ctx == PageContext::Private {
        let mut controls: Vec<ButtonSpec> = Vec::new();
        // 综合 <-> 最新 toggle: the label shows the mode you would switch TO.
        let (next_sort, sort_label) = if sort_code == "new" {
            ("rel", "♻️ 综合")
        } else {
            ("new", "🆕 最新")
        };
        controls.push(ButtonSpec::callback(
            sort_label,
            cb(kind_code, vsub_code, next_sort, minor_code),
        ));
        // 过滤 (minor content) toggle: 🔞 off -> on, 🔄 on -> off.
        let (next_minor, minor_label) = if req.minor_filter {
            ("0", "🔄 过滤")
        } else {
            ("1", "🔞 过滤")
        };
        controls.push(ButtonSpec::callback(
            minor_label,
            cb(kind_code, vsub_code, sort_code, next_minor),
        ));
        if let Some(previous) = resp.previous_cursor.as_deref() {
            controls.push(ButtonSpec::callback(
                "‹ 上一页",
                cb_cursor(kind_code, vsub_code, sort_code, previous, minor_code),
            ));
        }
        if let Some(next) = resp.next_cursor.as_deref() {
            controls.push(ButtonSpec::callback(
                "下一页",
                cb_cursor(kind_code, vsub_code, sort_code, next, minor_code),
            ));
        }
        controls.push(ButtonSpec::callback("🏠 返回首页", "a:nav.start"));
        rows.push(controls);
    }

    // The top result is a channel or group: offer its detail card.
    if ctx == PageContext::Private {
        if let Some(first) = resp.hits.first() {
            if matches!(first.document.doc_kind, DocKind::Channel | DocKind::Group) && first.document.peer_id != 0 {
                rows.push(vec![ButtonSpec::callback(
                    format!("「{}」详情与相关频道", truncate(&first.document.peer_title, 14)),
                    format!("a:search.peer:{}:{qid}", first.document.peer_id),
                )]);
            }
        }
    }

    if let Some(btn_ad) = &resp.button_sponsor {
        let href = tracked
            .and_then(|t| t.campaigns.get(&btn_ad.campaign_id).cloned())
            .unwrap_or_else(|| btn_ad.target_url.clone());
        if let Ok(parsed_url) = Url::parse(&href) {
            let label = truncate(&btn_ad.title, 30);
            let label = if label.chars().next().is_some_and(is_decoration) { label } else { format!("📌 {label}") };
            rows.push(vec![ButtonSpec::url(label, parsed_url.to_string())]);
        }
    }

    PageView::new("", html).with_capability("search.keyword").with_rows(rows)
}

pub fn render_peer_preview_card(card: &PeerPreviewCard, back_qid: &str) -> PageView {
    let p = &card.peer;
    let kind = if p.peer_type == "channel" { "📢 频道" } else { "👥 群组" };
    let mut html = format!("<b>{}</b>\n{}", escape_html(&truncate(&p.title, 40)), kind);
    if p.member_count > 0 {
        html.push_str(&format!(" · {}人", format_count(p.member_count as i64)));
    }
    if let Some(u) = &p.username {
        html.push_str(&format!(" · @{}", escape_html(u)));
    }
    if p.impersonation_risk {
        html.push_str(" · ⚠️ <b>疑似高仿</b>");
    }
    html.push('\n');
    if !p.about.trim().is_empty() {
        html.push_str(&format!("<blockquote expandable>{}</blockquote>\n", escape_html(&truncate(p.about.trim(), 600))));
    }

    if !card.top_documents.is_empty() {
        html.push_str("\n<b>近期内容</b>\n");
        for (i, d) in card.top_documents.iter().enumerate() {
            let title = clean_title(&d.title, &p.title, 30);
            html.push_str(&format!("{}. <a href=\"{}\">{}</a>", i + 1, escape_html(&d.url), escape_html(&title)));
            if d.views > 0 {
                html.push_str(&format!(" · {}次浏览", format_count(d.views as i64)));
            }
            html.push('\n');
        }
    }

    let related: Vec<&TgPeer> = card.similar_peers.iter().filter(|sp| sp.username.is_some()).collect();
    if !related.is_empty() {
        html.push_str("\n<b>相关频道</b>\n");
        for sp in related {
            let u = sp.username.as_deref().unwrap_or_default();
            html.push_str(&format!(
                "• <a href=\"https://t.me/{}\">{}</a>\n",
                escape_html(u),
                escape_html(&truncate(&sp.title, 24))
            ));
        }
    }

    let mut row = Vec::new();
    if let Some(u) = &p.username {
        if let Ok(url) = Url::parse(&format!("https://t.me/{u}")) {
            row.push(ButtonSpec::url("打开频道", url.to_string()));
        }
    }
    row.push(ButtonSpec::callback("‹ 返回结果", format!("s:{back_qid}:all:all:rel:1")));
    PageView::new("", html).with_capability("search.peer").with_rows(vec![row])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_cleaned_and_truncated() {
        assert_eq!(clean_title("| 次元互推◆群主自定义车队 | ● 中文字幕", "频道", 40), "次元互推◆群主自定义车队 | ● 中文字幕");
        assert_eq!(clean_title("🔥🔥 肥小菟狙王被暴打  #吃瓜   #抖音", "频道", 40), "肥小菟狙王被暴打");
        assert_eq!(clean_title("#吃瓜 #抖音", "吃瓜娱乐", 40), "吃瓜娱乐", "nothing left: fall back to the channel");
        assert_eq!(clean_title("【烟花国产】精选", "x", 40), "【烟花国产】精选", "brackets are content, not decoration");
        assert_eq!(clean_title("一二三四五六七八九十", "x", 6), "一二三四五…");
    }

    #[test]
    fn parses_search_callback_state_with_cursor_and_empty_first_page() {
        let parsed = parse_search_callback("s:qid1:all:photo:new:c1-0123456789abcdef:photo:1").unwrap();
        assert_eq!(parsed.qid, "qid1");
        assert_eq!(parsed.cat, "all");
        assert_eq!(parsed.vsub, "photo");
        assert_eq!(parsed.sort, "new");
        assert_eq!(parsed.cursor, Some("c1-0123456789abcdef"));
        assert_eq!(parsed.kind, "photo");
        assert!(parsed.minor);
        let first = parse_search_callback("s:qid1:all:all:rel::all:0").unwrap();
        assert_eq!(first.cursor, None, "empty cursor starts a fresh search");
        let legacy = parse_search_callback("s|qid2|channel").unwrap();
        assert_eq!(legacy.qid, "qid2");
        assert_eq!(legacy.cat, "channel");
        assert_eq!(legacy.cursor, None);
        assert!(!legacy.minor);
        assert!(parse_search_callback("a:ranking.board:newcomer").is_none());
        assert!("s:1234567890:all:all:rel:c1-0123456789abcdef:channel:0".len() <= 64);
    }

    #[test]
    fn search_control_row_has_conditional_next_and_home_after_filter() {
        let req = SearchRequest { raw_query: "测试".into(), page_size: 10, ..Default::default() };
        let resp = |has_next: bool| SearchResponse {
            query: "测试".into(),
            normalized_query: "测试".into(),
            extracted_codes: vec![],
            total_candidates: 25,
            page_number: 1,
            total_pages: 3,
            page_size: 10,
            has_next_page: has_next,
            next_cursor: has_next.then(|| "c1-0123456789abcdef".to_string()),
            previous_cursor: None,
            safe_ios_filtered_count: 0,
            latency_ms: 0,
            top_ad: None,
            button_sponsor: None,
            ranked_ads: vec![],
            hits: vec![],
            degraded: false,
            degraded_reason: None,
        };
        let page = render_search_page(&resp(true), &req, "qid", None, None, PageContext::Private);
        let row = page.rows.iter().find(|r| r.iter().any(|b| b.text.contains("过滤"))).unwrap();
        let labels: Vec<&str> = row.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["🆕 最新", "🔞 过滤", "下一页", "🏠 返回首页"], "{labels:?}");
        assert_eq!(row.last().unwrap().target, "a:nav.start");
        assert_eq!(row[2].target, "s:qid:all:all:rel:c1-0123456789abcdef:all:0");

        let last = render_search_page(&resp(false), &req, "qid", None, None, PageContext::Private);
        let row = last.rows.iter().find(|r| r.iter().any(|b| b.text.contains("过滤"))).unwrap();
        let labels: Vec<&str> = row.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["🆕 最新", "🔞 过滤", "🏠 返回首页"], "{labels:?}");
    }

    #[test]
    fn result_links_are_direct_tme_links_for_title_and_source() {
        let req = SearchRequest { raw_query: "测试".into(), ..Default::default() };
        let doc = IndexedDocument {
            doc_id: "msg:-1:12".into(),
            doc_kind: DocKind::Post,
            peer_id: -1,
            peer_username: Some("demo_chan".into()),
            peer_title: "示例频道".into(),
            message_id: Some(12),
            url: "https://t.me/demo_chan/12".into(),
            title: "示例标题".into(),
            body: "正文不应该出现在结果卡里".into(),
            media_codes: vec![],
            media_meta: Default::default(),
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: String::new(),
            views: 3,
            forwards: 0,
            replies: 0,
            impressions: 0,
            clicks: 0,
            simhash: 0,
            status: PEER_STATUS_INDEXED.into(),
            gate_reason: String::new(),
            published_at: chrono::Utc::now(),
            indexed_at: chrono::Utc::now(),
        };
        let resp = SearchResponse {
            query: "测试".into(),
            normalized_query: "测试".into(),
            extracted_codes: vec![],
            total_candidates: 1,
            page_number: 1,
            total_pages: 1,
            page_size: 10,
            has_next_page: false,
            next_cursor: None,
            previous_cursor: None,
            safe_ios_filtered_count: 0,
            latency_ms: 1,
            top_ad: None,
            button_sponsor: None,
            ranked_ads: vec![],
            hits: vec![RankedHit {
                document: doc,
                peer_tgcred: 0.2,
                peer_member_count: 100,
                impersonation_warning: false,
                is_short_preview_clip: false,
                folded_similar_count: 0,
                score: 1.0,
                breakdown: None,
            }],
            degraded: false,
            degraded_reason: None,
        };
        let page = render_search_page(&resp, &req, "qid", None, None, PageContext::Private);
        assert!(page.body.contains("<a href=\"https://t.me/demo_chan/12\">示例标题</a>"), "{}", page.body);
        assert!(page.body.contains("<a href=\"https://t.me/demo_chan\">示例频道</a>"), "{}", page.body);
        assert!(!page.body.contains("/r/"), "organic result links must not go through redirect: {}", page.body);
        assert!(!page.body.contains("正文不应该出现"), "body text must not be rendered: {}", page.body);
    }

    #[test]
    fn counts_read_naturally() {
        assert_eq!(format_count(980), "980");
        assert_eq!(format_count(65_432), "6.5万");
        assert_eq!(format_count(130_000), "13万");
        assert_eq!(format_count(210_000_000), "2.1亿");
    }

}



