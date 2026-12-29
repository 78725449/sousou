//! `ActionOutcome` → Telegram 投递：把中性结果渲染成 edit / send / 弹窗 / 页面。
//!
//! 从 `handlers/action_runtime.rs` 按概念拆分（§5.3 T1）：这里只回答
//! 「结果怎么送到 Telegram」，不构造 `ActionEnv`、不跑动作、不存会话。

use teloxide::prelude::*;
use teloxide::types::{
    CallbackQuery, ChatId, InlineKeyboardButton, InlineKeyboardMarkup, MessageId, ParseMode,
};
use url::Url;

use crate::actions::ActionOutcome;
use crate::handlers::{BotRuntimeContext, TgBot};
use crate::telegram_ui::show_callback_page;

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
) -> Result<(), teloxide::RequestError> {
    let chat_id = q.regular_message().map(|m| m.chat.id).unwrap_or(ChatId(q.from.id.0 as i64));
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
        ActionOutcome::Refresh { text, .. } => {
            // 旧模型里 refresh 会重渲 `menu::runtime` 的页面；页面已删（§11 步骤 6），
            // 只把文案回给用户。
            let _ = bot.answer_callback_query(q.id.clone());
            if let Some(text) = text {
                bot.send_message(q.from.id, text).await.map(|_| ()).ok();
            }
        }
        ActionOutcome::Ack => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
        }
    }
    let _ = action_id;
    Ok(())
}

