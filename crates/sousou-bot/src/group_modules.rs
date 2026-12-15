//! R-23 group module runtime: captcha, welcome and shield words from `group_settings`.

use crate::handlers::{BotRuntimeContext, TgBot};
use teloxide::prelude::*;
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup, ParseMode};

/// Handles group-level modules for one message. Returns `true` when the message was
/// consumed (deleted / answered) and must not fall through to search handling.
pub async fn handle_group_message(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
) -> Result<bool, teloxide::RequestError> {
    if !(msg.chat.is_group() || msg.chat.is_supergroup()) {
        return Ok(false);
    }
    let chat_id = msg.chat.id.0;
    let Ok(Some(settings)) = ctx.engine.storage.get_group_settings(chat_id).await else {
        return Ok(false);
    };

    // Shield words: delete messages containing any configured word.
    if let Some(text) = msg.text() {
        let lower = text.to_lowercase();
        if settings
            .shield_words
            .iter()
            .any(|w| !w.trim().is_empty() && lower.contains(&w.trim().to_lowercase()))
        {
            let _ = bot.delete_message(msg.chat.id, msg.id).await;
            return Ok(true);
        }
    }

    // New members: captcha prompt (if enabled) and/or welcome message.
    if let Some(newcomers) = msg.new_chat_members().filter(|list| !list.is_empty()) {
        if settings.captcha_enabled {
            for user in newcomers.iter() {
                let name = user.full_name();
                let kb = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
                    "✅ 我不是机器人",
                    format!("cap|{}|{}", chat_id, user.id.0),
                )]]);
                let _ = bot
                    .send_message(msg.chat.id, format!("👋 {}，请点击下方按钮完成验证。", name))
                    .reply_markup(kb)
                    .await;
            }
        }
        if let Some(cfg) = &settings.welcome_config {
            let text = cfg.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();
            if !text.is_empty() {
                let mut sent = bot
                    .send_message(msg.chat.id, text.to_string())
                    .parse_mode(ParseMode::Html);
                if let (Some(bt), Some(bu)) = (
                    cfg.get("button_text").and_then(|v| v.as_str()),
                    cfg.get("button_url").and_then(|v| v.as_str()),
                ) {
                    if let Ok(url) = url::Url::parse(bu) {
                        sent = sent.reply_markup(InlineKeyboardMarkup::new(vec![vec![
                            InlineKeyboardButton::url(bt.to_string(), url),
                        ]]));
                    }
                }
                let _ = sent.await;
            }
        }
        return Ok(true);
    }

    Ok(false)
}
