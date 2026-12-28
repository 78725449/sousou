//! Action registry <-> Telegram adapter.
//!
//! Feature handlers return neutral `ActionOutcome`s. This module is the only
//! place that turns them into Telegram edits/sends and that stores generic
//! `PendingActionSession`s. It contains no business/domain branches.
//!
//! 按概念拆分（§5.3 T1）：本文件只做「派发」（回调/消息 → `ActionEnv` → 执行动作）。
//! `ActionEnv` 与 Telegram 端口实现在 `handlers/action_env.rs`，
//! 结果投递与提示会话在 `handlers/action_delivery.rs`；
//! 两者在本文件 re-export，`handlers::action_runtime::XXX` 调用点不变。

use std::collections::BTreeMap;

use teloxide::prelude::*;
use teloxide::types::{CallbackQuery, ChatId, Message, MessageId};

use crate::actions::{self, ActionInput};
use crate::handlers::{BotRuntimeContext, TgBot};
use crate::telegram_ui::tg_display_name;

use super::action_env::{env, EnvArgs, TgChannelOps, TgModeration, TgRewardCheck};

// 投递与提示会话的入口：原路径转出，`handlers::action_runtime::XXX` 保持不变。
pub(crate) use super::action_delivery::{
    deliver_callback, deliver_message, send_prompt_for_message,
    show_callback_action_page, try_handle_pending_input,
};


/// Parse a direct action callback (`a:<action_id>[:key=value...]`) against
/// the registered action input schema. Unknown actions/fields are rejected so
/// callbacks never silently fall through to a dead alias path.
pub(crate) fn resolve_action_callback(action_id: &str, args: &[&str]) -> Option<(String, ActionInput)> {
    let entry = crate::compose::registry().get(action_id)?;
    let mut input = ActionInput::empty();
    for raw in args {
        let (key, value) = raw.split_once('=')?;
        let field = entry.def.input.fields.iter().find(|f| f.key == key)?;
        let parsed = match &field.kind {
            sousou_core::action::ValueKind::Number => value
                .parse::<i64>()
                .ok()
                .map(serde_json::Value::from),
            sousou_core::action::ValueKind::Bool => value
                .parse::<bool>()
                .ok()
                .map(serde_json::Value::from),
            sousou_core::action::ValueKind::Text | sousou_core::action::ValueKind::Select { .. } => {
                Some(serde_json::Value::from(value.to_string()))
            }
        }?;
        input = input.with(key, parsed);
    }
    Some((action_id.to_string(), input))
}

pub(crate) async fn execute_action_callback(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    action_id: &str,
    input: ActionInput,
) -> Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let name = tg_display_name(&q.from);
    let message = q.regular_message();
    let chat_id = message.map(|m| m.chat.id).unwrap_or(ChatId(uid));
    let in_private_chat = message.map(|m| m.chat.is_private()).unwrap_or(true);
    let port = TgRewardCheck { bot };
    let channel_ops = TgChannelOps { bot };
    let moderation = TgModeration { bot };
    let env = env(
        ctx,
        &port,
        EnvArgs {
            uid,
            display_name: &name,
            chat_id: Some(chat_id.0),
            in_private_chat,
            channel_ops: Some(&channel_ops),
            origin_page_id: None,
            origin_region_key: None,
            origin_button_id: None,
            message_id: message.map(|m| m.id.0),
            reply_to_message_id: None,
            moderation: Some(&moderation),
        },
    );
    let outcome = crate::compose::registry().execute(action_id, &env, input).await;
    deliver_callback(bot, q, ctx, action_id, outcome, None, None).await
}

/// Execute a MenuDoc `mi:<token>` interaction (action invocation or region continuation).
pub(crate) async fn execute_interaction_callback(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    token: &str,
) -> Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let name = tg_display_name(&q.from);
    let message = q.regular_message();
    let chat_id = message.map(|m| m.chat.id).unwrap_or(ChatId(uid));
    let payload = match actions::interaction::load(ctx, token, uid, chat_id.0).await {
        Ok(payload) => payload,
        Err(text) => {
            let _ = bot.answer_callback_query(q.id.clone()).text(text).show_alert(true).await;
            return Ok(());
        }
    };
    match payload {
        actions::InteractionPayload::ActionInvocation {
            action_id,
            inputs,
            origin_page_id,
            origin_region_key,
            origin_button_id,
            ..
        } => {
            let mut input = ActionInput::empty();
            for (k, v) in inputs {
                input = input.with(k, v);
            }
            let port = TgRewardCheck { bot };
            let channel_ops = TgChannelOps { bot };
            let moderation = TgModeration { bot };
            let in_private_chat = message.map(|m| m.chat.is_private()).unwrap_or(true);
            let env = env(
                ctx,
                &port,
                EnvArgs {
                    uid,
                    display_name: &name,
                    chat_id: Some(chat_id.0),
                    in_private_chat,
                    channel_ops: Some(&channel_ops),
                    origin_page_id: origin_page_id.as_deref(),
                    origin_region_key: origin_region_key.as_deref(),
                    origin_button_id: origin_button_id.as_deref(),
                    message_id: message.map(|m| m.id.0),
                    reply_to_message_id: None,
                    moderation: Some(&moderation),
                },
            );
            let outcome = crate::compose::registry().execute(&action_id, &env, input).await;
            deliver_callback(
                bot, q, ctx, &action_id, outcome,
                origin_page_id.as_deref(), origin_region_key.as_deref(),
            ).await
        }
        actions::InteractionPayload::RegionContinuation { page_id, region_key, next_inputs, .. } => {
            let mut runtime_inputs = BTreeMap::new();
            runtime_inputs.insert(region_key, next_inputs);
            match crate::menu::render_menu_page_result(
                ctx, uid, &name, &page_id, Some(chat_id.0), &runtime_inputs,
            ).await {
                Ok(page) => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_callback_action_page(bot, q, ctx, page).await;
                }
                Err(err) => {
                    let _ = bot.answer_callback_query(q.id.clone())
                        .text(format!("页面刷新失败：{err}"))
                        .show_alert(true)
                        .await;
                }
            }
            Ok(())
        }
    }
}

/// `execute_action_message` 的输入（§5.3 T4）。
pub(crate) struct ActionMessageInvocation<'a> {
    pub bot: &'a TgBot,
    pub ctx: &'a BotRuntimeContext,
    pub msg: &'a Message,
    pub uid: i64,
    pub display_name: &'a str,
    pub action_id: &'a str,
    pub input: ActionInput,
    /// 若有待续提示卡片，执行完回流到该 prompt 消息上。
    pub edit_prompt_id: Option<MessageId>,
}

pub(crate) async fn execute_action_message(
    req: ActionMessageInvocation<'_>,
) -> Result<(), teloxide::RequestError> {
    let ActionMessageInvocation { bot, ctx, msg, uid, display_name, action_id, input, edit_prompt_id } = req;
    let port = TgRewardCheck { bot };
    let channel_ops = TgChannelOps { bot };
    let moderation = TgModeration { bot };
    let env = env(
        ctx,
        &port,
        EnvArgs {
            uid,
            display_name,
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
    let mut env = env;
    env.reply_to_user_id = msg.reply_to_message()
        .and_then(|m| m.from.as_ref())
        .map(|u| u.id.0 as i64);
    let outcome = crate::compose::registry().execute(action_id, &env, input).await;
    deliver_message(bot, ctx, msg.chat.id, uid, action_id, outcome, edit_prompt_id).await
}

#[cfg(test)]
mod tests {
    use super::resolve_action_callback;

    #[test]
    fn direct_action_callback_is_schema_driven_and_rejects_legacy_aliases() {
        let (id, input) = resolve_action_callback("ads.order.view", &["order_id=42"]).unwrap();
        assert_eq!(id, "ads.order.view");
        assert_eq!(input.i64("order_id"), Some(42));
        assert!(resolve_action_callback("ads.center", &["order", "42"]).is_none());
        assert!(resolve_action_callback("ads.order.view", &["unknown=42"]).is_none());
        assert!(resolve_action_callback("ads.order.view", &["order_id"]).is_none());
    }
}
