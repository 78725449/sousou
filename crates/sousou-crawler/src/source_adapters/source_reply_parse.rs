//! MTProto 搜索回复的解析层（纯函数 + 消息视图）：把机器人回复（文本 / 内联按钮）
//! 归一成 `ReplyView`，再解析出公开用户名候选（`SearchHit`）与「下一页」回调。
//!
//! 由 `source_adapters.rs`（父模块）`mod source_reply_parse;` 挂载；执行链路（发关键词 /
//! 轮询 / 翻页）在 `source_mtproto.rs`，两边通过本模块的 `ReplyView` / `parse_reply`
//! 与 `reply_signature` / `reply_has_result_content` 衔接。
//!
//! 纯解析部分可单测（`source_adapters.rs` 的 `#[cfg(test)] mod tests` 直接用它）。

use grammers_client::message::Message as GrammersMessage;
use grammers_tl_types as tl;
use regex::Regex;
use sousou_core::public_username_from_raw;
use std::collections::HashSet;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SearchHit {
    pub username: String,
    pub title: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ReplyView {
    pub text: String,
    pub buttons: Vec<ReplyButton>,
}

#[derive(Debug, Clone)]
pub(crate) enum ReplyButton {
    Url { label: String, url: String },
    WebView { label: String, url: String },
    Callback { label: String, data: Vec<u8> },
    Other { label: String },
}

pub(crate) struct ParsedReply {
    pub hits: Vec<SearchHit>,
    pub next_callback: Option<Vec<u8>>,
}

static MENTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[\s(\[：:])@([a-zA-Z][a-zA-Z0-9_]{3,31})\b").expect("mention regex")
});

static TME_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:https?://)?(?:t\.me|telegram\.me)/(?:s/)?(?:[a-zA-Z][a-zA-Z0-9_]{3,31}|\+[a-zA-Z0-9_\-]{10,64}|joinchat/[a-zA-Z0-9_\-]{10,64})(?:\?[^\s]*)?",
    )
    .expect("tme link regex")
});

pub(super) fn parse_target_username(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(username) = public_username_from_raw(trimmed) {
        return Some(username);
    }
    let clean = trimmed.trim_start_matches('@').to_ascii_lowercase();
    if clean.len() >= 4
        && clean.len() <= 32
        && clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && clean.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
    {
        Some(clean)
    } else {
        None
    }
}

fn resource_username(raw: &str, exclude_username: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('?') || raw.contains('#') {
        return None;
    }
    let username = public_username_from_raw(raw)?;
    if username.eq_ignore_ascii_case(exclude_username) {
        return None;
    }
    Some(username)
}

pub(crate) fn is_next_page_label(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    if l.is_empty()
        || l.contains("上一页")
        || l.contains("上页")
        || l.contains("prev")
        || l.contains("back")
    {
        return false;
    }
    l.contains("下一页")
        || l.contains("下页")
        || l.contains("next")
        || matches!(l.as_str(), "»" | "›" | "→" | "➡" | "➡️" | ">" | ">>" | "»»")
}

pub(crate) fn parse_reply(view: &ReplyView, exclude_username: &str) -> ParsedReply {
    let mut hits = Vec::new();
    let mut next_callback = None;
    for button in &view.buttons {
        match button {
            ReplyButton::Url { label, url } | ReplyButton::WebView { label, url } => {
                if let Some(username) = resource_username(url, exclude_username) {
                    hits.push(SearchHit {
                        username,
                        title: label.trim().to_string(),
                    });
                }
            }
            ReplyButton::Callback { label, data } => {
                if next_callback.is_none() && is_next_page_label(label) {
                    next_callback = Some(data.clone());
                }
            }
            ReplyButton::Other { .. } => {}
        }
    }
    for matched in TME_LINK_RE.find_iter(&view.text) {
        let raw = matched.as_str();
        if raw.contains('?') {
            continue;
        }
        if let Some(username) = resource_username(raw, exclude_username) {
            let line = view
                .text
                .lines()
                .find(|line| line.contains(raw))
                .unwrap_or("")
                .trim();
            hits.push(SearchHit {
                username,
                title: line.chars().take(200).collect(),
            });
        }
    }
    for caps in MENTION_RE.captures_iter(&view.text) {
        let Some(username) = caps.get(1).map(|m| m.as_str().to_ascii_lowercase()) else {
            continue;
        };
        if username.eq_ignore_ascii_case(exclude_username) {
            continue;
        }
        hits.push(SearchHit {
            username,
            title: String::new(),
        });
    }
    ParsedReply {
        hits,
        next_callback,
    }
}

pub(super) fn append_hits(dst: &mut Vec<SearchHit>, seen: &mut HashSet<String>, src: Vec<SearchHit>) {
    for hit in src {
        if hit.username.is_empty() || !seen.insert(hit.username.to_lowercase()) {
            continue;
        }
        dst.push(hit);
    }
}

pub(crate) fn reply_has_result_content(view: &ReplyView, exclude_username: &str) -> bool {
    if !parse_reply(view, exclude_username).hits.is_empty() {
        return true;
    }
    view.buttons.iter().any(|button| {
        matches!(button, ReplyButton::Callback { label, .. } if is_next_page_label(label))
    })
}

pub(crate) fn reply_signature(view: &ReplyView) -> String {
    let mut parts = vec![view.text.clone()];
    for button in &view.buttons {
        match button {
            ReplyButton::Url { label, url } => {
                parts.push(label.clone());
                parts.push(url.clone());
            }
            ReplyButton::WebView { label, url } => {
                parts.push(label.clone());
                parts.push(url.clone());
            }
            ReplyButton::Callback { label, data } => {
                parts.push(label.clone());
                parts.push(format!("cb:{data:?}"));
            }
            ReplyButton::Other { label } => parts.push(label.clone()),
        }
    }
    parts.join("|")
}

pub(super) fn message_view(msg: &GrammersMessage) -> ReplyView {
    let mut view = ReplyView {
        text: msg.text().to_string(),
        buttons: Vec::new(),
    };
    if let Some(tl::enums::ReplyMarkup::ReplyInlineMarkup(markup)) = msg.reply_markup() {
        for row in markup.rows {
            let tl::enums::KeyboardInlineButtonRow::Row(row) = row;
            for button in row.buttons {
                let tl::enums::KeyboardInlineButton::Button(btn) = button;
                let label = btn.text.trim().to_string();
                match btn.r#type {
                    tl::enums::InlineButtonType::Url(u) => view.buttons.push(ReplyButton::Url {
                        label,
                        url: u.url,
                    }),
                    tl::enums::InlineButtonType::WebView(w) => {
                        view.buttons.push(ReplyButton::WebView {
                            label,
                            url: w.url,
                        })
                    }
                    tl::enums::InlineButtonType::Callback(cb) => {
                        view.buttons.push(ReplyButton::Callback {
                            label,
                            data: cb.data,
                        })
                    }
                    _ => view.buttons.push(ReplyButton::Other { label }),
                }
            }
        }
    }
    view
}

pub(super) fn has_result_content(msg: &GrammersMessage, exclude_username: &str) -> bool {
    reply_has_result_content(&message_view(msg), exclude_username)
}

pub(super) fn message_signature(msg: &GrammersMessage) -> String {
    reply_signature(&message_view(msg))
}
