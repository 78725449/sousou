//! Unified peer resolver (R-24): t.me card -> Bot API getChat -> (MTProto enrich in the pool).
//!
//! **现状（2026-12-29）**：本模块已从 crate 公开面移除（`mod resolver;` 私有），
//! 且尚无生产调用者——目前只有本文件的单测在用。R-24 落的三层解析实现与测试
//! 仍保留：后续定时刷新 / 后台「解析目标」要复用它时，直接从 crate 内引用即可，
//! 若要再对外提供，把需要的符号加回 `lib.rs` 的 `pub use` 列表。
//!
//! Tier 1 (`parse_tme_card`) reuses the existing `WebMirrorScraper::parse_mirror_html`
//! card parser (title, about, member count, kind) with zero account usage.
//! Tier 2 (`bot_api_get_chat`) asks the Bot API for the canonical numeric `chat_id`
//! and member count — no userbot quota, works for public @username chats.
//! Tier 3 (online count, full channel info) remains `MtprotoAccountPool::enrich`.

use crate::web_mirror::WebMirrorScraper;
use serde::{Deserialize, Serialize};
use sousou_core::{Result, SousouError};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedPeer {
    pub username: String,
    /// Numeric chat id when a tier provides it (Bot API `getChat`), else None.
    pub chat_id: Option<i64>,
    pub title: String,
    pub about: String,
    /// channel | group | bot | user
    pub kind: String,
    pub member_count: i32,
    /// Which tier produced / enriched the result: `tme_card` | `bot_api`
    pub source: String,
}

/// Tier 1: parse an already-fetched public `t.me/<username>` page (mirror or card).
#[allow(dead_code)] // 见文件头：R-24 实现，生产暂时无调用者，单测在用。
pub(crate) fn parse_tme_card(username: &str, html: &str) -> Option<ResolvedPeer> {
    let out = WebMirrorScraper::parse_mirror_html(username, html, 0).ok()?;
    Some(ResolvedPeer {
        username: username.to_string(),
        chat_id: None,
        title: out.peer.title,
        about: out.peer.about,
        kind: out.kind.label().to_string(),
        member_count: out.peer.member_count,
        source: "tme_card".to_string(),
    })
}

/// Tier 2: Bot API `getChat` (+ best-effort `getChatMemberCount`).
#[allow(dead_code)] // 见文件头。
pub(crate) async fn bot_api_get_chat(
    http: &reqwest::Client,
    api_base: &str,
    token: &str,
    username: &str,
) -> Option<ResolvedPeer> {
    let base = api_base.trim_end_matches('/');
    let resp = http
        .get(format!("{base}/bot{token}/getChat?chat_id=@{username}"))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: serde_json::Value = resp.json().await.ok()?;
    let r = body.get("result")?;
    let chat_id = r.get("id")?.as_i64()?;
    let kind = match r.get("type").and_then(|v| v.as_str()).unwrap_or("") {
        "channel" => "channel",
        "group" | "supergroup" => "group",
        "private" => "user",
        _ => "channel",
    };
    let title = r
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(username)
        .to_string();
    let about = r
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mut member_count = 0;
    if let Ok(count_resp) = http
        .get(format!("{base}/bot{token}/getChatMemberCount?chat_id={chat_id}"))
        .send()
        .await
        && let Ok(count_body) = count_resp.json::<serde_json::Value>().await
    {
        member_count = count_body
            .get("result")
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as i32;
    }

    Some(ResolvedPeer {
        username: username.to_string(),
        chat_id: Some(chat_id),
        title,
        about,
        kind: kind.to_string(),
        member_count,
        source: "bot_api".to_string(),
    })
}

/// Resolve a public @username through the chain: t.me card -> Bot API getChat.
#[allow(dead_code)] // 见文件头。
pub(crate) async fn resolve_peer(
    http: &reqwest::Client,
    username: &str,
    bot_token: Option<&str>,
    bot_api_base: &str,
) -> Result<ResolvedPeer> {
    let username = username.trim().trim_start_matches('@');
    if username.is_empty() {
        return Err(SousouError::NotFound("empty username".into()));
    }

    // Tier 1: t.me/<username> card (handles channel / group / bot / user cards).
    let mut resolved: Option<ResolvedPeer> = match http
        .get(format!("https://t.me/{username}"))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => match resp.text().await {
            Ok(html) => parse_tme_card(username, &html),
            Err(_) => None,
        },
        _ => None,
    };

    // Tier 2: Bot API getChat — canonical numeric chat_id, structured fields.
    if let Some(token) = bot_token.filter(|t| !t.trim().is_empty())
        && let Some(api) = bot_api_get_chat(http, bot_api_base, token.trim(), username).await
    {
        resolved = Some(match resolved {
            Some(mut card) => {
                card.chat_id = api.chat_id;
                if card.member_count == 0 {
                    card.member_count = api.member_count;
                }
                if card.about.is_empty() {
                    card.about = api.about;
                }
                card.source = "tme_card+bot_api".to_string();
                card
            }
            None => api,
        });
    }

    resolved.ok_or_else(|| {
        SousouError::NotFound(format!(
            "could not resolve @{username} via t.me card or Bot API getChat"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(extra: &str, action: &str) -> String {
        format!(
            r#"<html><body><div class="tgme_page">
              <div class="tgme_page_title"><span dir="auto">Card Title</span></div>
              <div class="tgme_page_extra">{extra}</div>
              <div class="tgme_page_description">A public card about text</div>
              <a class="tgme_action_button_new" href="tg://resolve?domain=x">{action}</a>
            </div></body></html>"#
        )
    }

    #[test]
    fn tme_card_tier_parses_group_and_channel() {
        let g = parse_tme_card("some_group", &card("17 212 members, 71 online", "View in Telegram")).unwrap();
        assert_eq!(g.kind, "group");
        assert_eq!(g.member_count, 17_212);
        assert_eq!(g.username, "some_group");
        assert_eq!(g.source, "tme_card");
        assert!(g.chat_id.is_none());

        let c = parse_tme_card("quiet_chan", &card("12.3K subscribers", "View in Telegram")).unwrap();
        assert_eq!(c.kind, "channel");
        assert_eq!(c.member_count, 12_300);
    }

    #[test]
    fn unparseable_html_yields_none() {
        assert!(parse_tme_card("x", "<html><body>nothing here</body></html>").is_none());
    }

    #[tokio::test]
    async fn resolve_peer_rejects_empty_username() {
        sousou_bootstrap::ensure_tls_provider();
        let http = reqwest::Client::new();
        assert!(resolve_peer(&http, "  ", None, "https://api.telegram.org").await.is_err());
    }
}
