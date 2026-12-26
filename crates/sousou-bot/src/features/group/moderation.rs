//! Atomic group moderation actions used by registered Utility commands.

use sousou_core::action::{
    ActionBindingMode, ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract,
};
use sousou_core::ids::ActionId;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const WARN_ID: &str = "group.moderation.warn";
pub const UNWARN_ID: &str = "group.moderation.unwarn";
pub const WARNS_ID: &str = "group.moderation.warns";
pub const MUTE_ID: &str = "group.moderation.mute";
pub const UNMUTE_ID: &str = "group.moderation.unmute";
pub const BAN_ID: &str = "group.moderation.ban";
pub const UNBAN_ID: &str = "group.moderation.unban";
pub const KICK_ID: &str = "group.moderation.kick";
pub const DELETE_ID: &str = "group.moderation.delete";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(mod_def(WARN_ID, "警告群成员"), warn);
    registry.register(mod_def(UNWARN_ID, "清除警告记录"), unwarn);
    registry.register(mod_def(WARNS_ID, "查看警告次数"), warns);
    registry.register(mod_def(MUTE_ID, "禁言群成员"), mute);
    registry.register(mod_def(UNMUTE_ID, "解除禁言"), unmute);
    registry.register(mod_def(BAN_ID, "封禁群成员"), ban);
    registry.register(mod_def(UNBAN_ID, "解封群成员"), unban);
    registry.register(mod_def(KICK_ID, "踢出群成员"), kick);
    registry.register(mod_def(DELETE_ID, "删除回复消息"), delete);
}

fn mod_def(id: &str, title: &str) -> ActionDef {
    ActionDef {
        id: ActionId::new(id),
        title: title.into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract::default(),
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn warn_store_key(chat_id: i64) -> String {
    format!("group_warns:{chat_id}")
}

fn target_from(env: &ActionEnv<'_>, input: &ActionInput) -> Option<i64> {
    if let Some(uid) = env.reply_to_user_id {
        return Some(uid);
    }
    input
        .str("command_args")
        .unwrap_or("")
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<i64>().ok())
}

async fn is_admin(env: &ActionEnv<'_>, chat_id: i64) -> bool {
    match env.moderation {
        Some(port) => port.is_admin(chat_id, env.uid).await,
        None => false,
    }
}

async fn audit(env: &ActionEnv<'_>, chat_id: i64, action: &str, target: Option<i64>) {
    let _ = env
        .ctx
        .engine()
        .storage
        .append_audit_log(
            "group.moderation",
            &format!("{chat_id}:{}", target.unwrap_or(0)),
            &serde_json::json!({
                "actor": env.uid,
                "action": action,
                "target": target,
                "chat_id": chat_id,
            }),
        )
        .await;
}

fn denied() -> ActionOutcome {
    ActionOutcome::Text("🔒 只有群主或管理员可以使用该管理命令。".into())
}

fn missing_target(command: &str) -> ActionOutcome {
    ActionOutcome::Text(format!("请回复目标消息或提供用户数字 ID 后使用 /{command}。"))
}

fn no_port() -> ActionOutcome {
    ActionOutcome::Text("当前环境不支持群管操作。".into())
}

fn warn<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        if !is_admin(env, chat_id).await { return denied(); }
        let Some(target) = target_from(env, &input) else { return missing_target("warn"); };
        let key = warn_store_key(chat_id);
        let mut warns = env.ctx.engine().storage.get_setting(&key).await.ok().flatten()
            .unwrap_or_else(|| serde_json::json!({}));
        if !warns.is_object() { warns = serde_json::json!({}); }
        let count = warns.get(target.to_string()).and_then(|v| v.as_i64()).unwrap_or(0) + 1;
        warns[target.to_string()] = serde_json::json!(count);
        let _ = env.ctx.engine().storage.put_setting(&key, &warns).await;
        audit(env, chat_id, "warn", Some(target)).await;
        ActionOutcome::Text(format!("⚠️ 已警告用户 {target}（累计 {count} 次）"))
    })
}

fn unwarn<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        if !is_admin(env, chat_id).await { return denied(); }
        let Some(target) = target_from(env, &input) else { return missing_target("unwarn"); };
        let key = warn_store_key(chat_id);
        let mut warns = env.ctx.engine().storage.get_setting(&key).await.ok().flatten()
            .unwrap_or_else(|| serde_json::json!({}));
        if let Some(obj) = warns.as_object_mut() {
            obj.remove(&target.to_string());
            let _ = env.ctx.engine().storage.put_setting(&key, &warns).await;
        }
        audit(env, chat_id, "unwarn", Some(target)).await;
        ActionOutcome::Text(format!("✅ 已清除用户 {target} 的警告记录"))
    })
}

fn warns<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        let target = target_from(env, &input).unwrap_or(env.uid);
        let key = warn_store_key(chat_id);
        let warns = env.ctx.engine().storage.get_setting(&key).await.ok().flatten()
            .unwrap_or_else(|| serde_json::json!({}));
        let count = warns.get(target.to_string()).and_then(|v| v.as_i64()).unwrap_or(0);
        ActionOutcome::Text(format!("📋 用户 {target} 当前警告次数：{count}"))
    })
}

fn mute<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        if !is_admin(env, chat_id).await { return denied(); }
        let Some(target) = target_from(env, &input) else { return missing_target("mute"); };
        let Some(port) = env.moderation else { return no_port(); };
        let ok = port.mute_member(chat_id, target, Some(1)).await;
        audit(env, chat_id, "mute", Some(target)).await;
        ActionOutcome::Text(if ok { format!("🔇 已禁言用户 {target}") } else { "禁言操作未能完成。".into() })
    })
}

fn unmute<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        if !is_admin(env, chat_id).await { return denied(); }
        let Some(target) = target_from(env, &input) else { return missing_target("unmute"); };
        let Some(port) = env.moderation else { return no_port(); };
        let ok = port.mute_member(chat_id, target, None).await;
        audit(env, chat_id, "unmute", Some(target)).await;
        ActionOutcome::Text(if ok { format!("🔊 已解除用户 {target} 的禁言") } else { "解除禁言操作未能完成。".into() })
    })
}

fn ban<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        if !is_admin(env, chat_id).await { return denied(); }
        let Some(target) = target_from(env, &input) else { return missing_target("ban"); };
        let Some(port) = env.moderation else { return no_port(); };
        let ok = port.ban_member(chat_id, target).await;
        audit(env, chat_id, "ban", Some(target)).await;
        ActionOutcome::Text(if ok { format!("🚫 已封禁用户 {target}") } else { "封禁操作未能完成。".into() })
    })
}

fn unban<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        if !is_admin(env, chat_id).await { return denied(); }
        let Some(target) = target_from(env, &input) else { return missing_target("unban"); };
        let Some(port) = env.moderation else { return no_port(); };
        let ok = port.unban_member(chat_id, target).await;
        audit(env, chat_id, "unban", Some(target)).await;
        ActionOutcome::Text(if ok { format!("✅ 已解封用户 {target}") } else { "解封操作未能完成。".into() })
    })
}

fn kick<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        if !is_admin(env, chat_id).await { return denied(); }
        let Some(target) = target_from(env, &input) else { return missing_target("kick"); };
        let Some(port) = env.moderation else { return no_port(); };
        let ok = port.kick_member(chat_id, target).await;
        audit(env, chat_id, "kick", Some(target)).await;
        ActionOutcome::Text(if ok { format!("👢 已踢出用户 {target}") } else { "踢出操作未能完成。".into() })
    })
}

fn delete<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Text("当前不在群聊中。".into()); };
        if !is_admin(env, chat_id).await { return denied(); }
        let Some(reply_id) = env.reply_to_message_id else {
            return ActionOutcome::Text("🗑 请回复要删除的消息后发送 /del。".into());
        };
        let Some(port) = env.moderation else { return no_port(); };
        let _ = port.delete_message(chat_id, reply_id).await;
        if let Some(message_id) = env.message_id {
            let _ = port.delete_message(chat_id, message_id).await;
        }
        audit(env, chat_id, "del", None).await;
        ActionOutcome::Ack
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::GroupModerationPort;
    use crate::features::test_support::{test_ctx, NoReward};

    struct MockMod {
        admin: bool,
        muted: std::sync::Mutex<Option<(i64, i64)>>,
    }

    #[async_trait::async_trait]
    impl GroupModerationPort for MockMod {
        async fn is_admin(&self, _chat_id: i64, _user_id: i64) -> bool { self.admin }
        async fn delete_message(&self, _chat_id: i64, _message_id: i32) -> bool { true }
        async fn mute_member(&self, chat_id: i64, user_id: i64, _until_unix: Option<i64>) -> bool {
            *self.muted.lock().unwrap() = Some((chat_id, user_id));
            true
        }
        async fn ban_member(&self, _chat_id: i64, _user_id: i64) -> bool { true }
        async fn unban_member(&self, _chat_id: i64, _user_id: i64) -> bool { true }
        async fn kick_member(&self, _chat_id: i64, _user_id: i64) -> bool { true }
    }

    #[tokio::test]
    async fn moderation_checks_admin_and_uses_reply_target() {
        let (ctx, _) = test_ctx(false).await;
        let reward = NoReward;
        let non_admin = MockMod { admin: false, muted: std::sync::Mutex::new(None) };
        let env = ActionEnv {
            ctx: &ctx, uid: 42, display_name: "tester", chat_id: Some(-100),
            in_private_chat: false, page_id: None, button_id: None,
            origin_page_id: None, origin_region_key: None, message_id: Some(10),
            reply_to_message_id: Some(9), reply_to_user_id: Some(77),
            reward: &reward, channel_ops: None, moderation: Some(&non_admin),
        };
        let out = crate::actions::registry().execute(WARN_ID, &env, ActionInput::empty()).await;
        assert!(matches!(out, ActionOutcome::Text(ref t) if t.contains("只有群主")), "{out:?}");

        let admin = MockMod { admin: true, muted: std::sync::Mutex::new(None) };
        let env = ActionEnv { moderation: Some(&admin), ..env };
        let out = crate::actions::registry().execute(MUTE_ID, &env, ActionInput::empty()).await;
        assert!(matches!(out, ActionOutcome::Text(ref t) if t.contains("已禁言用户 77")), "{out:?}");
        assert_eq!(*admin.muted.lock().unwrap(), Some((-100, 77)));
    }
}
