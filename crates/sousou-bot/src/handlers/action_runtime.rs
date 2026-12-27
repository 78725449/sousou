//! Action registry <-> Telegram adapter.
//!
//! Feature handlers return neutral `ActionOutcome`s. This module is the only
//! place that turns them into Telegram edits/sends and that stores generic
//! `PendingActionSession`s. It contains no business/domain branches.

use std::collections::BTreeMap;

use teloxide::prelude::*;
use teloxide::types::{
    CallbackQuery, ChatId, InlineKeyboardButton, InlineKeyboardMarkup, Message, MessageId,
    ParseMode,
};
use url::Url;

use crate::actions::{self, ActionEnv, ActionInput, ActionOutcome, ActionPrompt, SESSION_TTL};
use crate::handlers::{BotRuntimeContext, TgBot};
use crate::telegram_ui::{show_callback_page, tg_display_name};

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

fn env<'a>(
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

fn cancel_markup(label: Option<&str>) -> InlineKeyboardMarkup {
    let label = label.unwrap_or("取消");
    InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        label.to_string(),
        "a:system.cancel_input",
    )]])
}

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

async fn show_callback_action_page(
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

async fn deliver_callback(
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

async fn deliver_message(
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
