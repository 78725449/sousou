//! ActionEnv 的 Telegram 端口实现：环境构造与三个领域端口（奖励 / 频道 / 群管）。
//!
//! 从 `action_runtime.rs` 按概念拆出（§5.3 T1）：`action_runtime`（派发）、
//! `action_delivery`（投递）、`action_prompts`（提示会话）都只向下依赖本文件，
//! 三者之间不再互相引用。

use teloxide::prelude::*;
use teloxide::types::{ChatId, MessageId};

use crate::actions::{self, ActionEnv};
use crate::handlers::{BotRuntimeContext, TgBot};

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

/// [`env`] 的入参（§5.3 T4：13 个位置参数收 struct）。
///
/// 只有 `ctx` / `reward` 与下面这些“这一次动作的上下文”：
pub(crate) struct EnvArgs<'a> {
    pub uid: i64,
    pub display_name: &'a str,
    pub chat_id: Option<i64>,
    pub in_private_chat: bool,
    pub channel_ops: Option<&'a dyn actions::ChannelOpsPort>,
    pub origin_page_id: Option<&'a str>,
    pub origin_region_key: Option<&'a str>,
    pub origin_button_id: Option<&'a str>,
    pub message_id: Option<i32>,
    pub reply_to_message_id: Option<i32>,
    pub moderation: Option<&'a dyn actions::GroupModerationPort>,
}

pub(crate) fn env<'a>(
    ctx: &'a BotRuntimeContext,
    reward: &'a dyn actions::RewardCheckPort,
    args: EnvArgs<'a>,
) -> ActionEnv<'a> {
    ActionEnv {
        ctx,
        uid: args.uid,
        display_name: args.display_name,
        chat_id: args.chat_id,
        in_private_chat: args.in_private_chat,
        page_id: args.origin_page_id,
        button_id: args.origin_button_id,
        origin_page_id: args.origin_page_id,
        origin_region_key: args.origin_region_key,
        message_id: args.message_id,
        reply_to_message_id: args.reply_to_message_id,
        reply_to_user_id: None,
        reward,
        channel_ops: args.channel_ops,
        moderation: args.moderation,
    }
}
