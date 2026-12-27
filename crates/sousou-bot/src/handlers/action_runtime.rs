//! Action registry <-> Telegram adapter.
//!
//! Feature handlers return neutral `ActionOutcome`s. This module is the only
//! place that turns them into Telegram edits/sends and that stores generic
//! `PendingActionSession`s. It contains no business/domain branches.
//!
//! 按职责纵切（§5.3 T1/T2）：本文件只做「派发」（回调/消息 → `ActionEnv` → 执行动作）
//! 与领域端口的 Telegram 实现；投递在 `handlers/action_delivery.rs`，提示会话在
//! `handlers/action_prompts.rs`，两者的 `pub(crate)` 入口由本文件原路径转出
//! （`handlers::action_runtime::XXX` 调用点不变）。

use std::collections::BTreeMap;

use teloxide::prelude::*;
use teloxide::types::{CallbackQuery, ChatId, Message, MessageId};

use crate::actions::{self, ActionEnv, ActionInput};
use crate::handlers::{BotRuntimeContext, TgBot};
use crate::telegram_ui::tg_display_name;

// 投递与提示会话的入口：原路径转出，`handlers::action_runtime::XXX` 保持不变。
pub(crate) use super::action_delivery::{
    deliver_callback, deliver_message, show_callback_action_page,
};
pub(crate) use super::action_prompts::{
    save_prompt, send_prompt_for_message, try_handle_pending_input,
};

/// Optional Telegram-only port used by promotion actions. Wallet actions do
/// not call it, but every action environment receives a valid implementation.
pub(crate) struct TgRewardCheck<'a> {
    pub bot: &'a TgBot,
}

#[async_trait::async_trait]
impl actions::RewardCheckPort for TgRewardCheck<'_> {
    async fn user_display_name(&self, uid: i64) -> Option<String> {
        let chat = self.bot.get_chat(ChatId(uid)).await.ok()?;
        let mut name = chat.first_name().unwrap_or("").to_string();
        if let Some(last) = chat.last_name() {
            name.push(' ');
            name.push_str(last);
        }
        Some(name)
    }

    async fn user_bio(&self, uid: i64) -> Option<String> {
        let chat = self.bot.get_chat(ChatId(uid)).await.ok()?;
        Some(chat.bio().unwrap_or("").to_string())
    }

    async fn channel_member(&self, channel: &str, uid: i64) -> Option<bool> {
        use teloxide::types::{ChatMemberKind, Recipient, UserId};
        let channel = format!("@{channel}");
        match self
            .bot
            .get_chat_member(Recipient::ChannelUsername(channel), UserId(uid as u64))
            .await
        {
            Ok(member) => Some(matches!(
                member.kind,
                ChatMemberKind::Owner(_)
                    | ChatMemberKind::Administrator(_)
                    | ChatMemberKind::Member(_)
            )),
            Err(_) => None,
        }
    }
}

pub(crate) struct TgChannelOps<'a> {
    pub bot: &'a TgBot,
}

#[async_trait::async_trait]
impl actions::ChannelOpsPort for TgChannelOps<'_> {
    async fn inspect_chat(&self, chat_id: i64) -> Option<actions::InspectedChat> {
        let chat = self.bot.get_chat(ChatId(chat_id)).await.ok()?;
        let members = self
            .bot
            .get_chat_member_count(chat.id)
            .await
            .map(|n| n as i32)
            .unwrap_or(0);
        Some(actions::InspectedChat {
            chat_id: chat.id.0,
            title: chat.title().unwrap_or("未命名群组").to_string(),
            username: chat.username().map(str::to_string),
            is_channel: chat.is_channel(),
            member_count: members,
        })
    }

    async fn resolve_public(&self, username: &str) -> Option<actions::InspectedChat> {
        let chat = self
            .bot
            .get_chat(format!("@{}", username.trim_start_matches('@')))
            .await
            .ok()?;
        let members = self
            .bot
            .get_chat_member_count(chat.id)
            .await
            .map(|n| n as i32)
            .unwrap_or(0);
        Some(actions::InspectedChat {
            chat_id: chat.id.0,
            title: chat.title().unwrap_or("未命名频道").to_string(),
            username: chat.username().map(str::to_string),
            is_channel: chat.is_channel(),
            member_count: members,
        })
    }

    async fn is_bot_admin(&self, chat_id: i64) -> bool {
        let Ok(me) = self.bot.get_me().await else {
            return false;
        };
        crate::handlers::is_chat_admin(self.bot, ChatId(chat_id), me.id.0 as i64).await
    }

    async fn is_user_admin(&self, chat_id: i64, uid: i64) -> bool {
        crate::handlers::is_chat_admin(self.bot, ChatId(chat_id), uid).await
    }
}

pub(crate) struct TgModeration<'a> {
    pub bot: &'a TgBot,
}

#[async_trait::async_trait]
impl actions::GroupModerationPort for TgModeration<'_> {
    async fn is_admin(&self, chat_id: i64, user_id: i64) -> bool {
        crate::handlers::is_chat_admin(self.bot, ChatId(chat_id), user_id).await
    }

    async fn delete_message(&self, chat_id: i64, message_id: i32) -> bool {
        self.bot.delete_message(ChatId(chat_id), MessageId(message_id)).await.is_ok()
    }

    async fn mute_member(&self, chat_id: i64, user_id: i64, until_unix: Option<i64>) -> bool {
        let permissions = if until_unix.is_some() {
            teloxide::types::ChatPermissions::empty()
        } else {
            teloxide::types::ChatPermissions::all()
        };
        self.bot
            .restrict_chat_member(ChatId(chat_id), teloxide::types::UserId(user_id as u64), permissions)
            .await
            .is_ok()
    }

    async fn ban_member(&self, chat_id: i64, user_id: i64) -> bool {
        self.bot.ban_chat_member(ChatId(chat_id), teloxide::types::UserId(user_id as u64)).await.is_ok()
    }

    async fn unban_member(&self, chat_id: i64, user_id: i64) -> bool {
        self.bot.unban_chat_member(ChatId(chat_id), teloxide::types::UserId(user_id as u64)).await.is_ok()
    }

    async fn kick_member(&self, chat_id: i64, user_id: i64) -> bool {
        let uid = teloxide::types::UserId(user_id as u64);
        self.bot.ban_chat_member(ChatId(chat_id), uid).await.is_ok()
            && self.bot.unban_chat_member(ChatId(chat_id), uid).await.is_ok()
    }
}

pub(crate) fn env<'a>(
    ctx: &'a BotRuntimeContext,
    reward: &'a dyn actions::RewardCheckPort,
    uid: i64,
    display_name: &'a str,
    chat_id: Option<i64>,
    in_private_chat: bool,
    channel_ops: Option<&'a dyn actions::ChannelOpsPort>,
    origin_page_id: Option<&'a str>,
    origin_region_key: Option<&'a str>,
    origin_button_id: Option<&'a str>,
    message_id: Option<i32>,
    reply_to_message_id: Option<i32>,
    moderation: Option<&'a dyn actions::GroupModerationPort>,
) -> ActionEnv<'a> {
    ActionEnv {
        ctx,
        uid,
        display_name,
        chat_id,
        in_private_chat,
        page_id: origin_page_id,
        button_id: origin_button_id,
        origin_page_id,
        origin_region_key,
        message_id,
        reply_to_message_id,
        reply_to_user_id: None,
        reward,
        channel_ops,
        moderation,
    }
}

/// Parse a direct v5 action callback (`a:<action_id>[:key=value...]`) against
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
        uid,
        &name,
        Some(chat_id.0),
        in_private_chat,
        Some(&channel_ops),
        None,
        None,
        None,
        message.map(|m| m.id.0),
        None,
        Some(&moderation),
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
                uid,
                &name,
                Some(chat_id.0),
                in_private_chat,
                Some(&channel_ops),
                origin_page_id.as_deref(),
                origin_region_key.as_deref(),
                origin_button_id.as_deref(),
                message.map(|m| m.id.0),
                None,
                Some(&moderation),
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

pub(crate) async fn execute_action_message(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
    display_name: &str,
    action_id: &str,
    input: ActionInput,
    edit_prompt_id: Option<MessageId>,
) -> Result<(), teloxide::RequestError> {
    let port = TgRewardCheck { bot };
    let channel_ops = TgChannelOps { bot };
    let moderation = TgModeration { bot };
    let env = env(
        ctx,
        &port,
        uid,
        display_name,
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
