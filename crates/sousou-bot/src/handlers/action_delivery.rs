//! `ActionOutcome` → Telegram 投递：把中性结果渲染成 edit / send / 弹窗 / 页面。
//!
//! 从 `handlers/action_runtime.rs` 按概念拆分（§5.3 T1）：这里只回答
//! 「结果怎么送到 Telegram」，不构造 `ActionEnv`、不跑动作、不存会话。
//! `deliver_callback` 与 `deliver_message` 共用 `cancel_markup`。

use std::collections::BTreeMap;

use teloxide::prelude::*;
use teloxide::types::{
    CallbackQuery, ChatId, InlineKeyboardButton, InlineKeyboardMarkup, Message, MessageId,
    ParseMode,
};
use url::Url;

use crate::actions::{self, ActionOutcome, ActionPrompt, SESSION_TTL};
use crate::handlers::{BotRuntimeContext, TgBot};
use crate::telegram_ui::{show_callback_page, tg_display_name};

use super::action_env::{env, EnvArgs, TgChannelOps, TgModeration, TgRewardCheck};

/// 「取消输入」按钮：通用 pending session 的退出入口。
pub(crate) fn cancel_markup(label: Option<&str>) -> InlineKeyboardMarkup {
    let label = label.unwrap_or("取消");
    InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        label.to_string(),
        "a:system.cancel_input",
    )]])
}

pub(crate) async fn show_callback_action_page(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    page: sousou_core::view::PageView,
) {
    let actor = crate::render_frame::actor_from_callback(q, ctx);
    let trace = crate::render_frame::trace_from_callback_data(q.data.as_deref());
    let (text, kb) = crate::render_frame::page_parts_tracked(
        ctx,
        &actor,
        actor.entry_kind,
        &trace,
        page,
    )
    .await;
    show_callback_page(bot, q, &text, kb).await;
}

pub(crate) async fn deliver_callback(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    action_id: &str,
    outcome: ActionOutcome,
    origin_page_id: Option<&str>,
    origin_region_key: Option<&str>,
) -> Result<(), teloxide::RequestError> {
    let chat_id = q.regular_message().map(|m| m.chat.id).unwrap_or(ChatId(q.from.id.0 as i64));
    let uid = q.from.id.0 as i64;
    match outcome {
        ActionOutcome::Data { rows, .. } => {
            let text = format!("查询完成：{} 条结果。", rows.len());
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text(text)
                .show_alert(false)
                .await;
        }
        ActionOutcome::Url { url, message } => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let parsed = Url::parse(&url).ok();
            let text = message.unwrap_or_else(|| "请打开链接继续操作。".to_string());
            let mut markup = None;
            if let Some(parsed) = parsed {
                markup = Some(InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::url(
                    "🔗 打开链接",
                    parsed,
                )]]));
            }
            if let Some(message) = q.regular_message() {
                let mut edit = bot
                    .edit_message_text(message.chat.id, message.id, text)
                    .parse_mode(ParseMode::Html);
                if let Some(kb) = markup {
                    edit = edit.reply_markup(kb);
                }
                let _ = edit.await;
            }
        }
        ActionOutcome::Text(text) => {
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text(text)
                .show_alert(true)
                .await;
        }
        ActionOutcome::Page(page) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_callback_action_page(bot, q, ctx, page).await;
        }
        ActionOutcome::Toast { text } => {
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text(text)
                .show_alert(true)
                .await;
        }
        ActionOutcome::ToastThenPage { text, page } => {
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text(text)
                .show_alert(true)
                .await;
            show_callback_action_page(bot, q, ctx, page).await;
        }
        ActionOutcome::EditText(text) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if let Some(message) = q.regular_message() {
                let _ = bot
                    .edit_message_text(message.chat.id, message.id, text)
                    .parse_mode(ParseMode::Html)
                    .await;
            }
        }
        ActionOutcome::EditPromptText { prompt_id, text } => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let _ = bot
                .edit_message_text(chat_id, MessageId(prompt_id), text)
                .parse_mode(ParseMode::Html)
                .await;
        }
        ActionOutcome::PrivateText { text, .. } => {
            let _ = bot.answer_callback_query(q.id.clone()).text(text).show_alert(true).await;
        }
        ActionOutcome::Prompt(prompt) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let Some(message) = q.regular_message() else {
                send_prompt_for_message(bot, ctx, chat_id, uid, prompt).await?;
                return Ok(());
            };
            let edited = bot
                .edit_message_text(message.chat.id, message.id, prompt.text.clone())
                .parse_mode(ParseMode::Html)
                .reply_markup(cancel_markup(prompt.cancel_label.as_deref()))
                .await;
            let prompt_id = match edited {
                Ok(sent) => sent.id.0,
                Err(_) => {
                    let sent = bot
                        .send_message(message.chat.id, prompt.text.clone())
                        .parse_mode(ParseMode::Html)
                        .reply_markup(cancel_markup(prompt.cancel_label.as_deref()))
                        .await?;
                    sent.id.0
                }
            };
            save_prompt(ctx, uid, message.chat.id.0, prompt, prompt_id).await;
        }
        ActionOutcome::Refresh { scope, inputs, text } => {
            let name = tg_display_name(&q.from);
            let mut runtime_inputs = BTreeMap::new();
            let target_page: Option<String> = match (scope, origin_page_id) {
                (_, None) => None,
                (actions::RefreshScope::Body, Some(page_id)) => {
                    let body_inputs = crate::menu::runtime::body_refresh_inputs(
                        ctx, &page_id, &inputs, crate::menu::MenuMode::Published,
                    ).await;
                    if inputs.is_empty() || !body_inputs.is_empty() {
                        runtime_inputs = body_inputs;
                        Some(page_id.to_string())
                    } else {
                        None
                    }
                }
                (actions::RefreshScope::Region(Some(key)), Some(page_id)) => {
                    runtime_inputs.insert(key, inputs);
                    Some(page_id.to_string())
                }
                (actions::RefreshScope::Region(None), Some(page_id)) => {
                    if let Some(key) = origin_region_key {
                        runtime_inputs.insert(key.to_string(), inputs);
                        Some(page_id.to_string())
                    } else {
                        None
                    }
                }
            };
            let rendered = match target_page {
                Some(page_id) => crate::menu::render_menu_page_result(
                    ctx, uid, &name, &page_id, Some(chat_id.0), &runtime_inputs,
                ).await,
                None => Err("当前结果区不存在，无法刷新。".to_string()),
            };
            match rendered {
                Ok(page) => {
                    if let Some(text) = text {
                        let _ = bot.answer_callback_query(q.id.clone()).text(text).show_alert(true).await;
                    } else {
                        let _ = bot.answer_callback_query(q.id.clone()).await;
                    }
                    show_callback_action_page(bot, q, ctx, page).await;
                }
                Err(err) => {
                    let msg = match text {
                        Some(text) if err.contains("不存在") => text,
                        _ => format!("页面刷新失败：{err}"),
                    };
                    let _ = bot.answer_callback_query(q.id.clone()).text(msg).show_alert(true).await;
                }
            }
        }
        ActionOutcome::Ack => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
        }
    }
    let _ = action_id;
    Ok(())
}

pub(crate) async fn deliver_message(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat_id: ChatId,
    uid: i64,
    _action_id: &str,
    outcome: ActionOutcome,
    edit_prompt_id: Option<MessageId>,
) -> Result<(), teloxide::RequestError> {
    match outcome {
        ActionOutcome::Data { rows, .. } => {
            bot.send_message(chat_id, format!("查询完成：{} 条结果。", rows.len()))
                .await?;
        }
        ActionOutcome::Url { url, message } => {
            let text = message.unwrap_or_else(|| "请打开链接继续操作。".to_string());
            let mut req = bot
                .send_message(chat_id, text)
                .parse_mode(ParseMode::Html);
            if let Ok(parsed) = Url::parse(&url) {
                req = req.reply_markup(InlineKeyboardMarkup::new(vec![vec![
                    InlineKeyboardButton::url("🔗 打开链接", parsed),
                ]]));
            }
            req.await?;
        }
        ActionOutcome::Text(text) => {
            bot.send_message(chat_id, text)
                .parse_mode(ParseMode::Html)
                .await?;
        }
        ActionOutcome::Page(page) => {
            let (text, kb) = crate::render_frame::page_parts_from_view(page);
            bot.send_message(chat_id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
        }
        ActionOutcome::Toast { text } => {
            bot.send_message(chat_id, text).parse_mode(ParseMode::Html).await?;
        }
        ActionOutcome::ToastThenPage { text, page } => {
            bot.send_message(chat_id, text).await?;
            let (text, kb) = crate::render_frame::page_parts_from_view(page);
            bot.send_message(chat_id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
        }
        ActionOutcome::EditText(text) => {
            if let Some(prompt_id) = edit_prompt_id {
                if bot
                    .edit_message_text(chat_id, prompt_id, text.clone())
                    .parse_mode(ParseMode::Html)
                    .await
                    .is_ok()
                {
                    return Ok(());
                }
            }
            bot.send_message(chat_id, text).await?;
        }
        ActionOutcome::EditPromptText { prompt_id, text } => {
            if bot
                .edit_message_text(chat_id, MessageId(prompt_id), text.clone())
                .parse_mode(ParseMode::Html)
                .await
                .is_err()
            {
                bot.send_message(chat_id, text).await?;
            }
        }
        ActionOutcome::PrivateText { user_id, text, fallback } => {
            if bot.send_message(ChatId(user_id), text).parse_mode(ParseMode::Html).await.is_err() {
                bot.send_message(chat_id, fallback).parse_mode(ParseMode::Html).await?;
            }
        }
        ActionOutcome::Prompt(prompt) => {
            send_prompt_for_message(bot, ctx, chat_id, uid, prompt).await?;
        }
        ActionOutcome::Refresh { text, .. } => {
            if let Some(text) = text {
                bot.send_message(chat_id, text).await?;
            }
        }
        ActionOutcome::Ack => {}
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 提示会话（PendingActionSession）：存提示、发提示、消费用户下一条输入
// ---------------------------------------------------------------------------

/// 存一条提示会话：回填提示消息 id、写入绝对过期时间、镜像到 storage KV。
pub(crate) async fn save_prompt(
    ctx: &BotRuntimeContext,
    uid: i64,
    chat_id: i64,
    mut prompt: ActionPrompt,
    prompt_message_id: i32,
) {
    prompt.session.prompt_message_id = prompt_message_id;
    prompt.session.expires_at_unix_ms = actions::session::session_expiry_unix_ms(SESSION_TTL);
    ctx.action_sessions.prune(SESSION_TTL);
    ctx.action_sessions
        .set(uid, chat_id, prompt.session);
    // S-2：写内存后立刻镜像到 storage KV（内部已吞错，不阻塞主流程）。
    let _ = ctx.action_sessions.persist(uid).await;
}

/// 发一条带「取消」按钮的提示消息，并把会话存下来。
pub(crate) async fn send_prompt_for_message(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat_id: ChatId,
    uid: i64,
    prompt: ActionPrompt,
) -> Result<(), teloxide::RequestError> {
    let message = bot
        .send_message(chat_id, prompt.text.clone())
        .parse_mode(ParseMode::Html)
        .reply_markup(cancel_markup(prompt.cancel_label.as_deref()))
        .await?;
    save_prompt(ctx, uid, chat_id.0, prompt, message.id.0).await;
    Ok(())
}

/// Tries to consume the user's generic pending action session. Returns `false`
/// when there is no active session for this user, so the caller can continue
/// with other input flows.
pub(crate) async fn try_handle_pending_input(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
    text: &str,
) -> Result<bool, teloxide::RequestError> {
    // S-2：内存 miss 时回源 storage KV（`action_session:{uid}`），跨重启/跨节点接续。
    let storage = ctx.action_sessions.storage().cloned();
    let Some(stored) = ctx.action_sessions.get_or_load(storage.as_deref(), uid).await else {
        return Ok(false);
    };
    // `is_expired` 同时看进程内单调时钟（`SESSION_TTL` 兜底）与会话自带的
    // 绝对过期时间 `session.expires_at_unix_ms`（见 `actions/session.rs`）。
    if stored.is_expired(SESSION_TTL) || stored.session_expired() {
        ctx.action_sessions.remove_persisted(uid).await;
        bot.send_message(msg.chat.id, "⏳ 操作已过期，请重新点击按钮。")
            .await?;
        return Ok(true);
    }
    if stored.chat_id != msg.chat.id.0 {
        return Ok(false);
    }
    let Some(mut stored) = ctx.action_sessions.take_or_load(storage.as_deref(), uid).await else {
        return Ok(false);
    };
    let name = msg.from.as_ref().map(tg_display_name).unwrap_or_default();
    let port = TgRewardCheck { bot };
    let channel_ops = TgChannelOps { bot };
    let moderation = TgModeration { bot };
    let env = env(
        ctx,
        &port,
        EnvArgs {
            uid,
            display_name: &name,
            chat_id: Some(msg.chat.id.0),
            in_private_chat: msg.chat.is_private(),
            channel_ops: Some(&channel_ops),
            origin_page_id: None,
            origin_region_key: None,
            origin_button_id: None,
            message_id: Some(msg.id.0),
            reply_to_message_id: msg.reply_to_message().map(|m| m.id.0),
            moderation: Some(&moderation),
        },
    );
    let action_id = stored.session.action_id.to_string();
    let outcome = crate::compose::registry()
        .handle_input(&env, &mut stored.session, text)
        .await;
    deliver_message(
        bot,
        ctx,
        msg.chat.id,
        uid,
        &action_id,
        outcome,
        Some(MessageId(stored.session.prompt_message_id)),
    )
    .await?;
    Ok(true)
}
