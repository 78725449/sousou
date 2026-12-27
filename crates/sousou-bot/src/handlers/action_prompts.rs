//! 通用 `PendingActionSession` 的生命周期：保存提示、发送提示、消费用户下一条输入。
//!
//! 从 `handlers/action_runtime.rs` 按职责纵切（§5.3 T1/T2）：这里只回答
//! 「动作等待用户输入时怎么存、怎么发、怎么续」，不构造 `ActionEnv`、不做投递分支
//! （投递在 `handlers/action_delivery.rs`）。

use teloxide::prelude::*;
use teloxide::types::{Message, MessageId, ParseMode};

use crate::actions::{self, ActionPrompt, SESSION_TTL};
use crate::handlers::{BotRuntimeContext, TgBot};
use crate::telegram_ui::tg_display_name;

use super::action_delivery::{cancel_markup, deliver_message};
use super::action_runtime::{env, TgChannelOps, TgModeration, TgRewardCheck};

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
        uid,
        &name,
        Some(msg.chat.id.0),
        msg.chat.is_private(),
        Some(&channel_ops),
        None,
        None,
        None,
        Some(msg.id.0),
        msg.reply_to_message().map(|m| m.id.0),
        Some(&moderation),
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
