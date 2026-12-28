//! 外部频道/群组广告投放适配器：与主 Bot 共用 `bot_for_token`，不绕过统一 Bot 通道。

use teloxide::prelude::*;
use teloxide::sugar::request::RequestLinkPreviewExt;
use teloxide::types::{ChatId, MessageId, ParseMode, Recipient};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 发送一条带“广告”标记的投放到目标群/频道；`pin=true` 时在发送后置顶。
/// 返回 Telegram message_id；发送成功但置顶失败会返回带 message_id 的错误，交由订单进入投放异常。
pub async fn deliver_ad_message(
    token: &str,
    chat_ref: &str,
    slot_name: &str,
    title: &str,
    target_url: &str,
    content: &str,
    pin: bool,
) -> Result<i64, String> {
    let chat_ref = chat_ref.trim();
    let recipient = if let Ok(id) = chat_ref.parse::<i64>() {
        Recipient::Id(ChatId(id))
    } else if chat_ref.starts_with('@') {
        Recipient::ChannelUsername(chat_ref.to_string())
    } else {
        return Err("目标群/频道地址格式无效".into());
    };
    let bot = crate::profile::bot_for_token(token);
    let mut text = format!("📌 <b>广告</b> · {}\n<b>{}</b>", esc(slot_name), esc(title));
    if !content.trim().is_empty() {
        text.push('\n');
        text.push_str(&esc(content.trim()));
    }
    text.push_str(&format!("\n<a href=\"{}\">了解详情</a>", esc(target_url.trim())));
    let sent = bot
        .send_message(recipient.clone(), text)
        .parse_mode(ParseMode::Html)
        .disable_link_preview(true)
        .await
        .map_err(|e| format!("发送失败：{e}"))?;
    let message_id = sent.id.0;
    if pin {
        bot.pin_chat_message(recipient, MessageId(message_id))
            .disable_notification(true)
            .await
            .map_err(|e| format!("消息已发送（ID {}），但置顶失败：{e}", message_id))?;
    }
    Ok(message_id as i64)
}
