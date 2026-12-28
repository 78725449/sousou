//! 统一渲染帧：在交付/渲染边界把 `PageView` 的所有对外链接换成统一 traffic token，
//! 不把身份、token、事件细节散落到每个页面渲染函数里。
//!
//! - `actor_from_message` / `actor_from_callback`：适配器边界构造 `ActorContext`；
//! - `page_parts_tracked`：唯一把 PageView 变成 Telegram 消息的追踪出口（预览/测试仍走无副作用 `page_parts`）；
//! - 旧的 `q_` / `a_` 意图链接在这里换成 `traffic_tokens`，用户永远不会收到旧格式。

use crate::handlers::BotRuntimeContext;
use crate::page_view::{ButtonKind, PageView, PageViewTelegramExt};
use chrono::Utc;
use sousou_core::*;
use std::collections::HashMap;
use teloxide::types::{CallbackQuery, Chat, InlineKeyboardMarkup, Message};
use tracing::warn;

pub fn entry_kind_for_chat(chat: &Chat) -> EntryKind {
    if chat.is_private() {
        EntryKind::BotPrivate
    } else if chat.is_channel() {
        EntryKind::ContentEntry
    } else {
        EntryKind::OwnSearchGroup
    }
}

pub fn actor_from_message(msg: &Message, ctx: &BotRuntimeContext, entry_kind: EntryKind) -> ActorContext {
    let chat_type = if msg.chat.is_private() {
        ChatKind::Private
    } else if msg.chat.is_group() {
        ChatKind::Group
    } else if msg.chat.is_supergroup() {
        ChatKind::Supergroup
    } else if msg.chat.is_channel() {
        ChatKind::Channel
    } else {
        ChatKind::Unknown
    };
    let display_name = msg
        .from
        .as_ref()
        .map(|u| u.full_name())
        .unwrap_or_default();
    ActorContext {
        tg_user_id: msg.from.as_ref().map(|u| u.id.0 as i64),
        identity_source: IdentitySource::TelegramMessage,
        bot_id: ctx.bot_id,
        bot_username: ctx.endpoint.username.clone(),
        chat_id: Some(msg.chat.id.0),
        chat_type,
        entry_kind,
        display_name,
    }
}

pub fn actor_from_callback(q: &CallbackQuery, ctx: &BotRuntimeContext) -> ActorContext {
    let msg = q.regular_message();
    let chat = msg.map(|m| &m.chat);
    let chat_type = chat
        .map(|c| {
            if c.is_private() {
                ChatKind::Private
            } else if c.is_group() {
                ChatKind::Group
            } else if c.is_supergroup() {
                ChatKind::Supergroup
            } else if c.is_channel() {
                ChatKind::Channel
            } else {
                ChatKind::Unknown
            }
        })
        .unwrap_or(ChatKind::Private);
    let entry_kind = chat.map(entry_kind_for_chat).unwrap_or(EntryKind::BotPrivate);
    ActorContext {
        tg_user_id: Some(q.from.id.0 as i64),
        identity_source: IdentitySource::TelegramCallback,
        bot_id: ctx.bot_id,
        bot_username: ctx.endpoint.username.clone(),
        chat_id: chat.map(|c| c.id.0),
        chat_type,
        entry_kind,
        display_name: q.from.full_name(),
    }
}

/// 回调里若带 `s:<search_task_id>:...`，自动恢复搜索任务追踪。
pub fn trace_from_callback_data(data: Option<&str>) -> TrafficRef {
    let Some(data) = data else {
        return TrafficRef::default();
    };
    if let Some(rest) = data.strip_prefix("s:") {
        if let Some(first) = rest.split(':').next() {
            if let Ok(task_id) = first.parse::<i64>() {
                return TrafficRef {
                    search_task_id: Some(task_id),
                    ..Default::default()
                };
            }
        }
    }
    TrafficRef::default()
}

fn decode_attr_html(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn encode_attr_html(value: &str) -> String {
    value.replace('&', "&amp;").replace('"', "&quot;")
}

async fn wrap_html_links(
    builder: &TrafficLinkBuilder<'_>,
    actor: &ActorContext,
    trace: &TrafficRef,
    entry_kind: EntryKind,
    html: &str,
    cache: &mut HashMap<String, String>,
) -> String {
    if !builder.is_live() || !html.contains("href=\"") {
        return html.to_string();
    }
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(pos) = rest.find("href=\"") {
        out.push_str(&rest[..pos + 6]);
        let after = &rest[pos + 6..];
        let Some(end) = after.find('"') else {
            out.push_str(after);
            return out;
        };
        let raw_attr = &after[..end];
        let decoded = decode_attr_html(raw_attr);
        let wrapped = if let Some(hit) = cache.get(&decoded) {
            hit.clone()
        } else {
            let value = match builder.wrap_url(actor, trace, &decoded, entry_kind).await {
                Ok(v) => v,
                Err(e) => {
                    warn!("traffic link wrap failed: {e}");
                    decoded.clone()
                }
            };
            cache.insert(decoded.clone(), value.clone());
            value
        };
        if wrapped == decoded {
            out.push_str(raw_attr);
        } else {
            out.push_str(&encode_attr_html(&wrapped));
        }
        out.push('"');
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

async fn wrap_webapp_url(
    builder: &TrafficLinkBuilder<'_>,
    actor: &ActorContext,
    trace: &TrafficRef,
    entry_kind: EntryKind,
    raw_url: &str,
    cache: &mut HashMap<String, String>,
) -> String {
    if !builder.is_live() {
        return raw_url.to_string();
    }
    if let Some(hit) = cache.get(raw_url) {
        return hit.clone();
    }
    let Ok(mut url) = url::Url::parse(raw_url) else {
        return raw_url.to_string();
    };
    if !matches!(url.scheme(), "http" | "https") || url.query_pairs().any(|(k, _)| k == "traffic_token") {
        return raw_url.to_string();
    }
    let wrapped = match builder
        .mint_token(&MintRequest {
            actor,
            trace,
            purpose: TrafficPurpose::MenuLink,
            target_kind: "webapp",
            target_ref: raw_url,
            target_url: raw_url,
            entry_kind,
            meta: serde_json::json!({ "origin_surface": "webapp_button" }),
        })
        .await
    {
        Ok(token) => {
            url.query_pairs_mut().append_pair("traffic_token", &token.token);
            url.to_string()
        }
        Err(e) => {
            warn!("webapp traffic token mint failed: {e}");
            raw_url.to_string()
        }
    };
    cache.insert(raw_url.to_string(), wrapped.clone());
    wrapped
}

/// 把 PageView 中的所有外链/深链统一包成可追踪链接。渲染器自身保持纯函数。
///
/// 三个步骤：先收集所有需要签发 token 的按钮 URL 去重，再并发签发（一页 20 个外链
/// 原本是 20 次串行 DB 事务），最后回填到按钮。token 字符串由 `TrafficToken::new`
/// 在调用方生成、`create_traffic_tokens` 只做 INSERT（不回填 id），因此并发签发不改变
/// 语义：每条链接仍各自拿到一枚新 token，只是 DB 往返互相重叠。
pub async fn track_page_view(
    builder: &TrafficLinkBuilder<'_>,
    actor: &ActorContext,
    trace: &TrafficRef,
    entry_kind: EntryKind,
    mut page: PageView,
) -> PageView {
    if !builder.is_live() {
        return page;
    }
    let mut cache: HashMap<String, String> = HashMap::new();
    // 阶段一：收集需要 wrap 的 Url 按钮（去重，保留首次出现顺序）。
    let mut raw_urls: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for row in &page.rows {
        for button in row {
            if button.kind == ButtonKind::Url && seen.insert(button.target.clone()) {
                raw_urls.push(button.target.clone());
            }
        }
    }
    // 阶段二：并发 wrap（同一 URL 只 mint 一次）。
    if !raw_urls.is_empty() {
        let jobs = raw_urls.iter().map(|raw| async move {
            let wrapped = match builder.wrap_url(actor, trace, raw, entry_kind).await {
                Ok(v) => v,
                Err(e) => {
                    warn!("traffic button wrap failed: {e}");
                    raw.clone()
                }
            };
            (raw.clone(), wrapped)
        });
        for (raw, wrapped) in futures::future::join_all(jobs).await {
            cache.insert(raw, wrapped);
        }
    }
    // 阶段三：回填按钮目标；WebApp 按钮走带缓存的签发。
    for row in &mut page.rows {
        for button in row.iter_mut() {
            match button.kind {
                ButtonKind::Url => {
                    if let Some(hit) = cache.get(&button.target) {
                        button.target = hit.clone();
                    }
                }
                ButtonKind::WebApp => {
                    let raw = button.target.clone();
                    let wrapped =
                        wrap_webapp_url(builder, actor, trace, entry_kind, &raw, &mut cache).await;
                    button.target = wrapped;
                }
                ButtonKind::Callback | ButtonKind::SwitchInline => {}
            }
        }
    }
    if !page.body.is_empty() {
        page.body = wrap_html_links(
            builder,
            actor,
            trace,
            entry_kind,
            &page.body,
            &mut cache,
        )
        .await;
    }
    page
}

pub fn page_parts_from_view(page: PageView) -> (String, InlineKeyboardMarkup) {
    match page.into_telegram() {
        Ok(parts) => parts,
        Err(err) => {
            warn!("page view rejected: {err}");
            (
                "页面暂时无法显示，请返回 /start 重试。".to_string(),
                InlineKeyboardMarkup::new(Vec::<Vec<teloxide::types::InlineKeyboardButton>>::new()),
            )
        }
    }
}

/// 用户克隆 BOT 的根菜单/子菜单里的克隆入口：交付时改写为主 BOT `/start <clone_token>` 深链。
/// 页面渲染器保持纯函数；token 在这里按真实 actor + 血缘签发，唯一出口与 `track_page_view` 共用。
async fn rewrite_clone_entry_buttons(
    ctx: &BotRuntimeContext,
    actor: &ActorContext,
    entry_kind: EntryKind,
    trace: &TrafficRef,
    mut page: PageView,
) -> PageView {
    if ctx.owner_tg_uid.is_none() || ctx.preview {
        return page;
    }
    let is_clone_button = |button: &crate::page_view::ButtonSpec| -> bool {
        button.target.strip_prefix("a:").is_some_and(|rest| rest.starts_with("clone."))
    };
    if !page.rows.iter().flatten().any(is_clone_button) {
        return page;
    }
    let target = ctx
        .platform_bot_directory()
        .await
        .main_bot_username
        .filter(|u| {
            !u.is_empty()
                && !u.eq_ignore_ascii_case(ctx.endpoint.username.trim().trim_start_matches('@'))
        });
    let Some(target) = target else {
        // 没有任何可回跳的系统主 BOT 时，不保留一个点不开的克隆入口。
        for row in &mut page.rows {
            row.retain(|button| !is_clone_button(button));
        }
        page.rows.retain(|row| !row.is_empty());
        return page;
    };
    let builder = TrafficLinkBuilder::live(
        ctx.engine.storage.as_ref(),
        ctx.bot_id,
        ctx.endpoint.username.clone(),
        ctx.public_base_url.as_deref(),
    );
    let link = match builder
        .clone_bot_deep_link(actor, trace, &target, crate::sub_bot::CLONE_BOT_PAGE, entry_kind)
        .await
    {
        Ok(Some(link)) => link,
        Ok(None) => return page,
        Err(err) => {
            warn!("clone bot deep link mint failed: {err}");
            return page;
        }
    };
    for row in &mut page.rows {
        for button in row.iter_mut() {
            if is_clone_button(button) {
                button.kind = ButtonKind::Url;
                button.target = link.clone();
            }
        }
    }
    page
}

/// 实时交付唯一出口：按 actor + trace 追踪全部外链后再转成 Telegram 消息与键盘。
pub async fn page_parts_tracked(
    ctx: &BotRuntimeContext,
    actor: &ActorContext,
    entry_kind: EntryKind,
    trace: &TrafficRef,
    page: PageView,
) -> (String, InlineKeyboardMarkup) {
    let builder = TrafficLinkBuilder::live(
        ctx.engine.storage.as_ref(),
        ctx.bot_id,
        ctx.endpoint.username.clone(),
        ctx.public_base_url.as_deref(),
    );
    let page = rewrite_clone_entry_buttons(ctx, actor, entry_kind, trace, page).await;
    let page = track_page_view(&builder, actor, trace, entry_kind, page).await;
    page_parts_from_view(page)
}

/// 回调场景的追踪出口（统一从 CallbackQuery 构造 actor 与 trace）。
pub async fn page_parts_for_callback(
    ctx: &BotRuntimeContext,
    q: &CallbackQuery,
    page: PageView,
) -> (String, InlineKeyboardMarkup) {
    let actor = actor_from_callback(q, ctx);
    let trace = trace_from_callback_data(q.data.as_deref());
    page_parts_tracked(ctx, &actor, actor.entry_kind, &trace, page).await
}

/// 供发送搜索消息等场景使用的 token 构建器（管理员预览/测试不要调用）。
pub fn live_link_builder(ctx: &dyn crate::context::CapabilityContext) -> TrafficLinkBuilder<'_> {
    if ctx.preview() {
        TrafficLinkBuilder::preview(
            ctx.engine().storage.as_ref(),
            ctx.bot_id(),
            ctx.bot_username().to_string(),
            ctx.public_base_url(),
        )
    } else {
        TrafficLinkBuilder::live(
            ctx.engine().storage.as_ref(),
            ctx.bot_id(),
            ctx.bot_username().to_string(),
            ctx.public_base_url(),
        )
    }
}

pub fn now_utc() -> chrono::DateTime<Utc> {
    Utc::now()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_view::ButtonSpec;
    use sousou_storage::MemoryStorage;

    #[tokio::test]
    async fn builder_wraps_legacy_intents_and_external_urls_without_preview_writes() {
        let storage = MemoryStorage::new();
        storage.put_query_token("qid", "星际穿越").await.unwrap();
        let builder = TrafficLinkBuilder::live(&storage, 1, "test_bot", Some("https://s.example"));
        let actor = ActorContext {
            tg_user_id: Some(42),
            identity_source: IdentitySource::TelegramMessage,
            bot_id: 1,
            bot_username: "test_bot".to_string(),
            chat_id: Some(42),
            chat_type: ChatKind::Private,
            entry_kind: EntryKind::BotPrivate,
            display_name: "tester".to_string(),
        };
        let trace = TrafficRef::default();

        let search_link = builder
            .wrap_url(&actor, &trace, "https://t.me/test_bot?start=q_qid", EntryKind::BotPrivate)
            .await
            .unwrap();
        assert!(search_link.starts_with("https://t.me/test_bot?start=t"), "{search_link}");
        let token = search_link.split("start=").nth(1).unwrap();
        let row = storage.get_traffic_token(token).await.unwrap().unwrap();
        assert_eq!(row.purpose, "search_intent");
        assert_eq!(row.target_ref, "星际穿越");

        let referral_link = builder
            .wrap_url(&actor, &trace, "https://t.me/test_bot?start=a_99", EntryKind::BotPrivate)
            .await
            .unwrap();
        let rtoken = referral_link.split("start=").nth(1).unwrap();
        let rrow = storage.get_traffic_token(rtoken).await.unwrap().unwrap();
        assert_eq!(rrow.purpose, "referral");
        assert_eq!(rrow.target_ref, "99");

        let clone_link = builder
            .clone_bot_deep_link(&actor, &trace, "main_bot", "me_clone_bot", EntryKind::BotPrivate)
            .await
            .unwrap()
            .expect("clone deep link");
        assert!(clone_link.starts_with("https://t.me/main_bot?start=t"), "{clone_link}");
        let preserved = builder
            .wrap_url(&actor, &trace, &clone_link, EntryKind::BotPrivate)
            .await
            .unwrap();
        assert_eq!(preserved, clone_link, "issued cross-bot clone deep link must stay direct");

        let external = builder
            .wrap_url(&actor, &trace, "https://t.me/other_channel", EntryKind::BotPrivate)
            .await
            .unwrap();
        assert!(external.starts_with("https://s.example/r/t"), "{external}");
        let add_group = builder
            .wrap_url(&actor, &trace, "https://t.me/test_bot?startgroup=add", EntryKind::BotPrivate)
            .await
            .unwrap();
        assert_eq!(add_group, "https://t.me/test_bot?startgroup=add");

        let preview = TrafficLinkBuilder::preview(&storage, 1, "test_bot", Some("https://s.example"));
        assert_eq!(
            preview
                .wrap_url(&actor, &trace, "https://example.com/x", EntryKind::Menu)
                .await
                .unwrap(),
            "https://example.com/x"
        );
    }

    #[tokio::test]
    async fn track_page_view_rewrites_buttons_and_html_links() {
        let storage = MemoryStorage::new();
        storage.put_query_token("qid", "电影").await.unwrap();
        let builder = TrafficLinkBuilder::live(&storage, 1, "test_bot", Some("https://s.example"));
        let actor = ActorContext {
            tg_user_id: Some(42),
            identity_source: IdentitySource::TelegramMessage,
            bot_id: 1,
            bot_username: "test_bot".to_string(),
            chat_id: Some(42),
            chat_type: ChatKind::Private,
            entry_kind: EntryKind::BotPrivate,
            display_name: "tester".to_string(),
        };
        let page = PageView::new(
            "",
            "<a href=\"https://t.me/test_bot?start=q_qid\">搜索</a>",
        )
        .with_rows(vec![vec![ButtonSpec::url("external", "https://example.com/x")]]);
        let tracked = track_page_view(
            &builder,
            &actor,
            &TrafficRef::default(),
            EntryKind::BotPrivate,
            page,
        )
        .await;
        assert!(tracked.body.contains("start=t"), "{}", tracked.body);
        assert!(
            tracked.rows[0][0].target.starts_with("https://s.example/r/t"),
            "{}",
            tracked.rows[0][0].target
        );

        let preview = TrafficLinkBuilder::preview(&storage, 1, "test_bot", Some("https://s.example"));
        let original = PageView::new("", "<a href=\"https://example.com/x\">x</a>")
            .with_rows(vec![vec![ButtonSpec::url("external", "https://example.com/x")]]);
        let tracked_preview = track_page_view(
            &preview,
            &actor,
            &TrafficRef::default(),
            EntryKind::BotPrivate,
            original,
        )
        .await;
        assert!(tracked_preview.body.contains("https://example.com/x"));
        assert_eq!(tracked_preview.rows[0][0].target, "https://example.com/x");
    }

    #[tokio::test]
    async fn botfather_and_managed_newbot_links_stay_direct() {
        let storage = MemoryStorage::new();
        let builder = TrafficLinkBuilder::live(&storage, 1, "test_bot", Some("https://s.example"));
        let actor = ActorContext {
            tg_user_id: Some(42),
            identity_source: IdentitySource::TelegramMessage,
            bot_id: 1,
            bot_username: "test_bot".to_string(),
            chat_id: Some(42),
            chat_type: ChatKind::Private,
            entry_kind: EntryKind::BotPrivate,
            display_name: "tester".to_string(),
        };
        for link in [
            "https://t.me/newbot/test_bot/bot",
            "https://t.me/BotFather",
            "https://t.me/BotFather?start=newbot",
            "https://t.me/BotFather?start=setuserpic",
        ] {
            let wrapped = builder
                .wrap_url(&actor, &TrafficRef::default(), link, EntryKind::BotPrivate)
                .await
                .unwrap();
            assert_eq!(wrapped, link, "Telegram-native link must stay direct");
        }
    }
}
