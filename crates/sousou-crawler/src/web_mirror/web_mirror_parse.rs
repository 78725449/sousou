//! WebMirror 的 HTML 解析层：把 `t.me/s/<name>` 的频道页与 `t.me/<name>` 名片页
//! 解析成 `WebMirrorCrawlOutput` / `IndexedDocument`（选择器、消息阶段函数、计数与容量换算）。
//!
//! 由 `web_mirror.rs`（父模块）`mod web_mirror_parse;` 挂载，再把用到的项转出到本模块。
//! 拆分理由（docs/code-quality-standard.md §5.3）：父文件超过 600 生产行上限，
//! 「解析」这一概念独立成文件后，父文件只剩 `WebMirrorScraper` 与取页/翻页主流程。

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use scraper::{ElementRef, Html, Selector};
use sousou_core::*;

use crate::discovery::{extract_snowball_targets, SnowballTarget};
use crate::web_mirror::{AccountKind, WebMirrorCrawlOutput};

/// Either a channel card (what the `t.me/s/<name>` feed header says about the chat) or a
/// completely absent preview, which the caller reports as a not-found error.
pub(super) fn parse_channel_card(
    dom: &Html,
    sels: &MirrorSelectors,
) -> Result<Option<ChannelCard>> {
    let Some(title_el) = dom.select(&sels.title).next() else {
        return Ok(None);
    };
    let title = title_el.text().collect::<Vec<_>>().join(" ").trim().to_string();
    let about = dom
        .select(&sels.desc)
        .next()
        .map(|e| e.text().collect::<Vec<_>>().join(" ").trim().to_string())
        .unwrap_or_default();

    let member_count = dom
        .select(&sels.counter)
        .next()
        .map(|e| parse_human_counter(&e.text().collect::<Vec<_>>().join("")))
        .unwrap_or(0);

    Ok(Some(ChannelCard {
        title,
        about,
        member_count,
    }))
}

/// Turns one `.tgme_widget_message` into its indexed document, collecting the links,
/// forward origins, highest message id and primary username it contributes into `acc`.
/// Returns `None` when the message carries no usable id (no `data-post="<name>/<id>"`).
pub(super) fn parse_message(
    username: &str,
    peer_title: &str,
    peer_id: i64,
    msg_el: ElementRef<'_>,
    sels: &MirrorSelectors,
    acc: &mut MirrorAccumulator,
) -> Option<IndexedDocument> {
    let msg_id = record_message_id(msg_el, acc)?;
    let (body, link_and_fwd_targets) = collect_message_links(username, msg_el, sels, acc);
    acc.snowball_targets.extend(link_and_fwd_targets);

    let details = parse_message_details(msg_el, sels);
    let doc_kind = message_doc_kind(msg_el, sels, &details);

    Some(indexed_message(
        MessageContext {
            username,
            peer_title,
            peer_id,
            msg_id,
        },
        body,
        details,
        doc_kind,
    ))
}

/// `data-post` bookkeeping: parses the message id, bumps the page's highest id and
/// remembers the primary username. `None` when the message carries no usable id.
pub(super) fn record_message_id(msg_el: ElementRef<'_>, acc: &mut MirrorAccumulator) -> Option<i64> {
    let data_post = msg_el.value().attr("data-post").unwrap_or_default();
    let msg_id: i64 = data_post
        .split('/')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if msg_id <= 0 {
        return None;
    }
    acc.max_msg_id = acc.max_msg_id.max(msg_id as i32);
    if acc.post_username.is_none() {
        acc.post_username = data_post
            .split('/')
            .next()
            .filter(|u| !u.is_empty())
            .map(|u| u.to_ascii_lowercase());
    }
    Some(msg_id)
}

/// Message text plus every link it contributes: the body's own links first, then the
/// `href` targets, then the forwarded-from channel (in that order). The forwarded-from
/// channel is also appended to `acc.forward_usernames`, for TGCred graph edges.
pub(super) fn collect_message_links(
    username: &str,
    msg_el: ElementRef<'_>,
    sels: &MirrorSelectors,
    acc: &mut MirrorAccumulator,
) -> (String, Vec<SnowballTarget>) {
    let body = msg_el
        .select(&sels.text)
        .next()
        .map(|t| t.text().collect::<Vec<_>>().join(" ").trim().to_string())
        .unwrap_or_default();

    let mut targets = extract_snowball_targets(&body);
    // Most promotion posts hide the target behind anchor text ("点击加入") or an
    // inline button, so the href attributes carry far more links than the text.
    targets.extend(link_targets(msg_el, &sels.link, username));

    // Track forwarded-from channel for TGCred graph edges!
    if let Some(fwd_el) = msg_el.select(&sels.fwd).next()
        && let Some(href) = fwd_el.value().attr("href")
        && let Some(SnowballTarget::PublicUsername(fwd_uname)) = SnowballTarget::parse_single(href)
        && fwd_uname != username
    {
        acc.forward_usernames.push(fwd_uname.clone());
        targets.push(SnowballTarget::PublicUsername(fwd_uname));
    }
    (body, targets)
}

/// Views, publish time and media facts read off one message element.
pub(super) struct MessageDetails {
    views: i32,
    published_at: DateTime<Utc>,
    duration_secs: Option<u32>,
    has_video: bool,
    doc_file_name: Option<String>,
    doc_size_bytes: Option<u64>,
}

pub(super) fn parse_message_details(msg_el: ElementRef<'_>, sels: &MirrorSelectors) -> MessageDetails {
    let views = msg_el
        .select(&sels.views)
        .next()
        .map(|v| parse_human_counter(&v.text().collect::<Vec<_>>().join("")))
        .unwrap_or(0);

    let published_at = msg_el
        .select(&sels.time)
        .next()
        .and_then(|t| t.value().attr("datetime"))
        .and_then(|dt| DateTime::parse_from_rfc3339(dt).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);

    let duration_secs = msg_el
        .select(&sels.duration)
        .next()
        .and_then(|d| parse_duration_str(&d.text().collect::<Vec<_>>().join("")));
    let has_video = duration_secs.is_some() || msg_el.select(&sels.video_wrap).next().is_some();

    let doc_file_name = msg_el
        .select(&sels.doc_title)
        .next()
        .map(|d| d.text().collect::<Vec<_>>().join(" ").trim().to_string());
    let doc_size_bytes = msg_el
        .select(&sels.doc_extra)
        .next()
        .and_then(|d| parse_human_bytes(&d.text().collect::<Vec<_>>().join("")));

    MessageDetails {
        views,
        published_at,
        duration_secs,
        has_video,
        doc_file_name,
        doc_size_bytes,
    }
}

/// Photo and voice posts were filed as plain text, which made picture- and
/// voice-based channels look like they post nothing but short notes.
pub(super) fn message_doc_kind(
    msg_el: ElementRef<'_>,
    sels: &MirrorSelectors,
    details: &MessageDetails,
) -> DocKind {
    if details.has_video {
        DocKind::Video
    } else if details.doc_file_name.is_some() {
        DocKind::File
    } else if msg_el.select(&sels.voice).next().is_some() {
        DocKind::Audio
    } else if msg_el.select(&sels.photo).next().is_some() {
        DocKind::Photo
    } else {
        DocKind::Post
    }
}

/// Where a message lives, as the parsers above resolved it.
pub(super) struct MessageContext<'a> {
    username: &'a str,
    peer_title: &'a str,
    peer_id: i64,
    msg_id: i64,
}

/// Assembles the indexed document out of the parsed stages.
pub(super) fn indexed_message(
    ctx: MessageContext<'_>,
    body: String,
    details: MessageDetails,
    doc_kind: DocKind,
) -> IndexedDocument {
    let MessageContext {
        username,
        peer_title,
        peer_id,
        msg_id,
    } = ctx;
    let MessageDetails {
        views,
        published_at,
        duration_secs,
        has_video,
        doc_file_name,
        doc_size_bytes,
    } = details;

    let title = doc_file_name
        .clone()
        .unwrap_or_else(|| first_line_summary(&body, peer_title));

    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{msg_id}"),
        doc_kind,
        peer_id,
        peer_username: Some(username.to_string()),
        peer_title: peer_title.to_string(),
        message_id: Some(msg_id),
        url: format!("https://t.me/{username}/{msg_id}"),
        title,
        body,
        media_codes: Vec::new(),
        media_meta: MediaMeta {
            duration_secs,
            file_size_bytes: doc_size_bytes,
            file_name: doc_file_name,
            has_direct_media: has_video || doc_size_bytes.is_some(),
            ..Default::default()
        },
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: String::new(),
        status: PEER_STATUS_INDEXED.to_string(),
        gate_reason: String::new(),
        views,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at,
        indexed_at: Utc::now(),
    }
}

/// The chat header of a `t.me/s/<name>` page: title, "about" text and member count.
pub(super) struct ChannelCard {
    pub(super) title: String,
    pub(super) about: String,
    pub(super) member_count: i32,
}

/// Everything `parse_mirror_html` collects while walking the message feed.
#[derive(Default)]
pub(super) struct MirrorAccumulator {
    pub(super) documents: Vec<IndexedDocument>,
    pub(super) forward_usernames: Vec<String>,
    pub(super) snowball_targets: Vec<SnowballTarget>,
    pub(super) max_msg_id: i32,
    /// Primary username seen in the first usable `data-post="<name>/<id>"`.
    pub(super) post_username: Option<String>,
}

/// Selectors the web-mirror parsers share, compiled once per page instead of once per message.
pub(super) struct MirrorSelectors {
    title: Selector,
    pub(super) desc: Selector,
    counter: Selector,
    pub(super) msg: Selector,
    text: Selector,
    views: Selector,
    duration: Selector,
    video_wrap: Selector,
    doc_title: Selector,
    doc_extra: Selector,
    photo: Selector,
    voice: Selector,
    fwd: Selector,
    time: Selector,
    pub(super) link: Selector,
    pub(super) channel_info: Selector,
}

pub(super) fn mirror_selectors() -> MirrorSelectors {
    MirrorSelectors {
        title: Selector::parse(".tgme_channel_info_header_title, .tgme_page_title").unwrap(),
        desc: Selector::parse(".tgme_channel_info_description, .tgme_page_description").unwrap(),
        counter: Selector::parse(".tgme_channel_info_counter .counter_value, .tgme_page_extra").unwrap(),
        msg: Selector::parse(".tgme_widget_message").unwrap(),
        text: Selector::parse(".tgme_widget_message_text").unwrap(),
        views: Selector::parse(".tgme_widget_message_views").unwrap(),
        duration: Selector::parse(".tgme_widget_message_video_duration, time.message_video_duration").unwrap(),
        video_wrap: Selector::parse(".tgme_widget_message_video_player, video").unwrap(),
        doc_title: Selector::parse(".tgme_widget_message_document_title").unwrap(),
        doc_extra: Selector::parse(".tgme_widget_message_document_extra").unwrap(),
        photo: Selector::parse(".tgme_widget_message_photo_wrap").unwrap(),
        voice: Selector::parse(".tgme_widget_message_voice, .tgme_widget_message_voice_player, .tgme_widget_message_roundvideo_player").unwrap(),
        fwd: Selector::parse("a.tgme_widget_message_forwarded_from_name").unwrap(),
        time: Selector::parse("a.tgme_widget_message_date time").unwrap(),
        link: Selector::parse("a[href]").unwrap(),
        channel_info: Selector::parse(".tgme_channel_info").unwrap(),
    }
}

/// Classifies a `t.me/<name>` card from its subtitle ("17 212 members, 71 online",
/// "12.3K subscribers", "@handle") and action button ("Start Bot", "Send Message").
pub(super) fn classify_profile(extra: &str, action: &str) -> AccountKind {
    let extra_l = extra.to_ascii_lowercase();
    let action_l = action.to_ascii_lowercase();
    if extra_l.contains("member") {
        AccountKind::Group
    } else if extra_l.contains("subscriber") {
        AccountKind::Channel
    } else if action_l.contains("bot") {
        AccountKind::Bot
    } else {
        AccountKind::User
    }
}

/// Snowball targets from every link inside `root`, minus links back to `self_username`.
pub(super) fn link_targets(root: ElementRef<'_>, link_sel: &Selector, self_username: &str) -> Vec<SnowballTarget> {
    let mut out = Vec::new();
    for a in root.select(link_sel) {
        let Some(href) = a.value().attr("href") else { continue };
        if let Some(domain) = href
            .strip_prefix("tg://resolve?domain=")
            .map(|d| d.split('&').next().unwrap_or(d))
        {
            if let Some(t) = SnowballTarget::parse_single(domain) {
                out.push(t);
            }
            continue;
        }
        out.extend(extract_snowball_targets(href));
    }
    out.retain(|t| !matches!(t, SnowballTarget::PublicUsername(u) if u == self_username));
    out
}

pub(super) fn oldest_message_id(docs: &[IndexedDocument]) -> i64 {
    docs.iter().filter_map(|d| d.message_id).min().unwrap_or(0)
}

/// 历史翻页条件：stop_at=0 表示完整补历史（full）；否则停止在已索引最新消息之前。
pub(super) fn can_page_history(current_len: usize, max_messages: usize, oldest: i64, stop_at_msg_id: i64) -> bool {
    current_len < max_messages && oldest > stop_at_msg_id.max(1)
}

/// Recomputes aggregate peer fields over all collected pages and dedupes link lists.
pub(super) fn finalize(out: &mut WebMirrorCrawlOutput) {
    if !out.documents.is_empty() {
        out.peer.avg_views =
            out.documents.iter().map(|d| d.views.max(0) as f64).sum::<f64>() / out.documents.len() as f64;
        out.peer.last_message_at = out.documents.iter().map(|d| d.published_at).max();
        out.peer.last_crawled_msg_id = out
            .documents
            .iter()
            .filter_map(|d| d.message_id)
            .max()
            .unwrap_or(0)
            .min(i32::MAX as i64) as i32;
    }
    let mut seen = HashSet::new();
    out.snowball_targets.retain(|t| seen.insert(t.clone()));
    let mut seen_fwd = HashSet::new();
    out.forward_usernames.retain(|u| seen_fwd.insert(u.clone()));
}
pub(super) fn first_line_summary(body: &str, fallback: &str) -> String {
    let line = body.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        fallback.to_string()
    } else {
        line.chars().take(90).collect()
    }
}

/// Parses Telegram's human counters: "26.3K", "1.2M subscribers", "17 212 members",
/// "3,481". A K/M suffix only counts when it stands alone, so the "M" of "members" is
/// not read as "million".
pub(super) fn parse_human_counter(raw: &str) -> i32 {
    let s = raw.trim().replace(['\u{a0}', '\u{202f}', '\u{2009}'], " ");
    let mut chars = s.chars().peekable();
    let mut number = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() || c == '.' || ((c == ' ' || c == ',') && !number.is_empty()) {
            number.push(c);
            chars.next();
        } else {
            break;
        }
    }
    // A space may separate thousands ("17 212") or end the number ("26.3K members");
    // either way it is not part of the value.
    let digits: String = number.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    let Ok(val) = digits.parse::<f64>() else {
        return 0;
    };
    let suffix = chars.next().map(|c| c.to_ascii_uppercase());
    let standalone = chars.peek().map(|c| !c.is_ascii_alphabetic()).unwrap_or(true);
    let scaled = match (suffix, standalone) {
        (Some('K'), true) => val * 1_000.0,
        (Some('M'), true) => val * 1_000_000.0,
        (Some('B'), true) => val * 1_000_000_000.0,
        _ => val,
    };
    scaled.min(i32::MAX as f64) as i32
}

/// "17 212 members, 71 online" -> (17212, 71); "12.3K subscribers" -> (12300, 0).
pub(super) fn parse_member_line(extra: &str) -> (i32, i32) {
    let mut parts = extra.split(',');
    let first = parts.next().map(parse_human_counter).unwrap_or(0);
    let online = parts
        .find(|p| p.to_ascii_lowercase().contains("online"))
        .map(parse_human_counter)
        .unwrap_or(0);
    (first, online)
}

pub(super) fn parse_duration_str(raw: &str) -> Option<u32> {
    let parts: Vec<u32> = raw
        .trim()
        .split(':')
        .filter_map(|p| p.trim().parse::<u32>().ok())
        .collect();
    match parts.as_slice() {
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

pub(super) fn parse_human_bytes(raw: &str) -> Option<u64> {
    let upper = raw.to_ascii_uppercase();
    let num_str: String = upper
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let val = num_str.parse::<f64>().ok()?;
    if upper.contains("GB") {
        Some((val * 1024.0 * 1024.0 * 1024.0) as u64)
    } else if upper.contains("MB") {
        Some((val * 1024.0 * 1024.0) as u64)
    } else if upper.contains("KB") {
        Some((val * 1024.0) as u64)
    } else {
        None
    }
}
