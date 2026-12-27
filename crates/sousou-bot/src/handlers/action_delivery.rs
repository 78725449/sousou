//! `ActionOutcome` → Telegram 投递：把中性结果渲染成 edit / send / 弹窗 / 页面。
//!
//! 从 `handlers/action_runtime.rs` 按职责纵切（§5.3 T1/T2）：这里只回答
//! 「结果怎么送到 Telegram」，不构造 `ActionEnv`、不跑动作、不存会话。
//! `deliver_callback` 与 `deliver_message` 共用 `cancel_markup`。

use std::collections::BTreeMap;

use teloxide::prelude::*;
use teloxide::types::{
    CallbackQuery, ChatId, InlineKeyboardButton, InlineKeyboardMarkup, MessageId, ParseMode,
};
use url::Url;

use crate::actions::{self, ActionOutcome};
use crate::handlers::{BotRuntimeContext, TgBot};
use crate::telegram_ui::{show_callback_page, tg_display_name};

use super::action_runtime::{save_prompt, send_prompt_for_message};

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
                    let body_inputs = crate::menu::v5_runtime::body_refresh_inputs(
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
