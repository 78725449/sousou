//! 群内命令与群管命令模块：搜索命令、群管配置、群内搜索发送。
//! 从 handlers.rs 按命令用例纵切，父模块按原路径重新导出共享 helper。

use super::*;

/// 取命令头（去掉参数和 @bot 后缀），例如 `/start@my_bot` → `/start`。
pub(crate) fn command_head(text: &str) -> &str {
    text.split_whitespace()
        .next()
        .unwrap_or("")
        .split('@')
        .next()
        .unwrap_or("")
}

/// 精确匹配命令名并返回参数部分；不匹配返回 None。
pub(crate) fn command_args<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let head = text.split_whitespace().next()?;
    let cmd = head.split('@').next().unwrap_or(head);
    cmd.eq_ignore_ascii_case(name).then(|| text[head.len()..].trim())
}

pub(crate) fn user_label(msg: &Message) -> String {
    msg.from
        .as_ref()
        .map(|u| match &u.username {
            Some(uname) => format!("@{uname}"),
            None => u.full_name(),
        })
        .unwrap_or_default()
}

/// 关键词长度单位：半角 ASCII 按 1，全角/其他字符按 2（与 itboy 门禁口径一致）。
pub(crate) fn search_text_units(text: &str) -> usize {
    text.chars()
        .map(|c| if (c as u32) <= 0x7F { 1 } else { 2 })
        .sum()
}

/// Runs a search and posts the first result page. In groups the reply quotes the
/// question, is sent silently and is removed after `auto_delete_secs`.
/// 结果/广告链接通过唯一 TrafficLinkBuilder 签发，渲染层不自行拼跳转 URL。
pub(crate) struct SendSearchRequest<'a> {
    pub bot: &'a TgBot,
    pub ctx: &'a BotRuntimeContext,
    pub actor: &'a ActorContext,
    pub initial_token: Option<String>,
    pub chat_id: ChatId,
    pub query_text: &'a str,
    pub user_name: &'a str,
    /// `Some((chat_id, message_id, auto_delete_secs))` 表示群内问答回复。
    pub group: Option<(i64, MessageId, u32)>,
}

pub(crate) async fn send_search(req: SendSearchRequest<'_>) -> std::result::Result<(), teloxide::RequestError> {
    let SendSearchRequest { bot, ctx, actor, initial_token, chat_id, query_text, user_name, group } = req;
    let chat_title = if group.is_some() {
        ctx.engine
            .storage
            .get_group_settings(chat_id.0)
            .await
            .ok()
            .flatten()
            .map(|g| g.chat_title)
            .unwrap_or_default()
    } else {
        "私聊".to_string()
    };
    let opts = crate::features::search::service::SearchOptions {
        chat_id: Some(chat_id.0),
        chat_title,
        user_name: user_name.to_string(),
        source_group_id: group.map(|g| g.0),
        initial_token: initial_token.clone(),
        create_task: true,
        record_search_log: true,
        group_context: group.is_some(),
    };
    match crate::features::search::service::execute(ctx, actor, query_text, opts).await {
        crate::features::search::service::SearchOutcome::Page { page, task, trace, hit_count, elapsed_ms } => {
            let (html, kb) = crate::render_frame::page_parts_tracked(
                ctx, actor, actor.entry_kind, &trace, page,
            ).await;
            let mut send = bot
                .send_message(chat_id, html)
                .parse_mode(ParseMode::Html)
                .disable_link_preview(true)
                .reply_markup(kb);
            if let Some((_, question_id, _)) = group {
                send = send.reply_parameters(ReplyParameters::new(question_id)).disable_notification(true);
            }
            let sent = match send.await {
                Ok(sent) => sent,
                Err(e) => {
                    if let Some(t) = &task {
                        crate::features::search::service::finish_search_task(
                            ctx.engine.storage.as_ref(),
                            t.id, "failed", hit_count as i32, elapsed_ms, None, &e.to_string(),
                        ).await;
                    }
                    return Err(e);
                }
            };
            if let Some(t) = &task {
                crate::features::search::service::finish_search_task(
                    ctx.engine.storage.as_ref(),
                    t.id, "done", hit_count as i32, elapsed_ms, Some(sent.id.0), "",
                ).await;
            }
            if let Some((_, _, auto_delete_secs)) = group.filter(|g| g.2 > 0) {
                crate::jobs::enqueue_delete_message(
                    ctx, chat_id.0, sent.id.0, auto_delete_secs, task.as_ref().map(|t| t.id),
                ).await;
            }
        }
        crate::features::search::service::SearchOutcome::SafetyBlocked { task, elapsed_ms } => {
            if let Some(t) = &task {
                crate::features::search::service::finish_search_task(
                    ctx.engine.storage.as_ref(),
                    t.id, "failed", 0, elapsed_ms, None, "safety_blocked",
                ).await;
            }
            bot.send_message(chat_id, "⛔ 查询包含平台违禁红线词汇，已拦截。").await?;
        }
        crate::features::search::service::SearchOutcome::Error { message, task, elapsed_ms } => {
            if let Some(t) = &task {
                crate::features::search::service::finish_search_task(
                    ctx.engine.storage.as_ref(),
                    t.id, "failed", 0, elapsed_ms, None, &message,
                ).await;
            }
            if message == "请输入关键词。" {
                bot.send_message(chat_id, "请输入关键词。").await?;
            } else {
                warn!("Search execution error: {message}");
            }
        }
    }
    Ok(())
}

/// True when `user_id` is the creator or an administrator of the chat.
pub(crate) async fn is_chat_admin(bot: &TgBot, chat_id: ChatId, user_id: i64) -> bool {
    bot.get_chat_member(chat_id, UserId(user_id as u64))
        .await
        .map(|m| m.is_privileged())
        .unwrap_or(false)
}

/// The group's creator, who receives the search revenue share. Falls back to `fallback`
/// (an admin who acted) when Telegram hides the creator.
pub(crate) async fn resolve_group_owner(bot: &TgBot, chat_id: ChatId, fallback: Option<i64>) -> Option<i64> {
    if let Ok(admins) = bot.get_chat_administrators(chat_id).await {
        if let Some(owner) = admins.iter().find(|m| m.is_owner()) {
            return Some(owner.user.id.0 as i64);
        }
    }
    fallback
}

/// Loads the group's settings, creating them on first use, and re-binds the revenue
/// owner to the actual creator if the stored owner is no longer an admin (e.g. rows
/// claimed by an arbitrary member before ownership was verified).
pub(crate) async fn ensure_group_settings(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat: &teloxide::types::Chat,
    acting_admin: Option<i64>,
) -> GroupSettings {
    let existing = ctx.engine.storage.get_group_settings(chat.id.0).await.ok().flatten();
    let owner_still_valid = match &existing {
        Some(gs) => is_chat_admin(bot, chat.id, gs.owner_tg_uid).await,
        None => false,
    };
    let mut gs = existing.unwrap_or(GroupSettings {
        chat_id: chat.id.0,
        chat_title: chat.title().unwrap_or("Group").to_string(),
        chat_username: chat.username().map(str::to_string),
        owner_tg_uid: 0,
        trigger_mode: "prefix".to_string(),
        auto_delete_secs: 60,
        allow_public_index: chat.username().is_some(),
        safe_mode: false,
        ..Default::default()
    });
    if !owner_still_valid {
        if let Some(owner) = resolve_group_owner(bot, chat.id, acting_admin).await {
            gs.owner_tg_uid = owner;
        }
    }
    gs.chat_title = chat.title().unwrap_or(&gs.chat_title).to_string();
    gs.chat_type = if chat.is_channel() { "channel".to_string() } else { "group".to_string() };
    if gs.owner_tg_uid != 0 {
        crate::features::group::save_group_settings(ctx.engine.storage.as_ref(), &gs).await;
    }
    gs
}
