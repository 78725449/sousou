//! Atomic `submit.create` action. Telegram admin checks go through the
//! `ChannelOpsPort` injected into `ActionEnv`.

use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract,
    InputSource, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::*;
use sousou_algo::SafetySentinel;
use sousou_crawler::SnowballTarget;

use crate::actions::{
    ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionPrompt, ActionRegistry, InspectedChat,
};

pub const SUBMIT_CREATE_ID: &str = "submit.create";
const MAX_TARGETS: usize = 10;

pub fn register(registry: &mut ActionRegistry) {
    registry.register_with_input(def(), submit_create, Some(submit_create_input));
}

fn def() -> ActionDef {
    ActionDef {
        id: ActionId::new(SUBMIT_CREATE_ID),
        title: "创建收录申请".into(),
        description: String::new(),
        input: ActionInputSchema {
            fields: vec![ActionInputField {
                key: "target".into(), label: "目标群组/频道".into(), kind: ValueKind::Text,
                required: false, allowed_sources: vec![InputSource::UserInput],
            }],
        },
        output: ActionOutputContract::default(),
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Direct,
    }
}

fn submit_create<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let target = input
            .str("target")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| input.str("command_args").map(str::trim).filter(|s| !s.is_empty()));
        if let Some(target) = target {
            return ActionOutcome::Toast { text: submit_text(env, target).await };
        }
        if !env.in_private_chat {
            if let Some(chat_id) = env.chat_id {
                return ActionOutcome::Toast { text: submit_chat(env, chat_id).await };
            }
        }
        ActionOutcome::Prompt(ActionPrompt::new(
            "📥 请发送要收录的群组/频道 <code>@username</code> 或 <code>https://t.me/...</code>；发送 /cancel 取消。",
            SUBMIT_CREATE_ID, "submit_target", std::collections::BTreeMap::new(),
        ))
    })
}

fn submit_create_input<'a>(
    env: &'a ActionEnv<'a>,
    _session: &'a mut sousou_core::action::PendingActionSession,
    text: &'a str,
) -> ActionFuture<'a> {
    Box::pin(async move { ActionOutcome::Toast { text: submit_text(env, text).await } })
}

fn parse_targets(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |u: String, out: &mut Vec<String>| {
        let u = u.trim().trim_start_matches('@').to_ascii_lowercase();
        if !u.is_empty() && !u.starts_with('+') && !out.iter().any(|x| x == &u) {
            out.push(u);
        }
    };
    for link in sousou_core::extract_link_candidates(text, &[]) {
        push(link.username, &mut out);
    }
    if out.is_empty() {
        if let Some(SnowballTarget::PublicUsername(u)) = SnowballTarget::parse_single(text) {
            push(u, &mut out);
        }
    }
    out.truncate(MAX_TARGETS);
    out
}

async fn submit_text(env: &ActionEnv<'_>, text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return "📥 用法：<code>/submit @channel_username</code> 或 <code>/submit https://t.me/+InviteHash</code>".into();
    }
    if SafetySentinel::check_text(text).is_err() {
        return "⛔ 触发安全红线规则，拒绝收录。".into();
    }
    let targets = parse_targets(text);
    if targets.is_empty() {
        return "⚠️ 没有识别到可核验的公开群组/频道用户名，请发送 @username。".into();
    }
    let mut replies = Vec::new();
    for username in targets {
        replies.push(submit_public(env, &username).await);
    }
    replies.join("\n\n")
}

async fn submit_chat(env: &ActionEnv<'_>, chat_id: i64) -> String {
    let Some(port) = env.channel_ops else { return "⚠️ 当前无法核验群组/频道。".into(); };
    let Some(chat) = port.inspect_chat(chat_id).await else { return "⚠️ 无法读取当前群组/频道信息。".into(); };
    if !port.is_bot_admin(chat.chat_id).await || !port.is_user_admin(chat.chat_id, env.uid).await {
        return "⛔ 收录前置条件未满足：请先把机器人拉进群组/频道并设为管理员，再由群主或管理员提交。".into();
    }
    submit_inspected(env, &chat).await
}

async fn submit_public(env: &ActionEnv<'_>, username: &str) -> String {
    let Some(port) = env.channel_ops else { return "⚠️ 当前无法从私聊核验目标。".into(); };
    let Some(chat) = port.resolve_public(username).await else {
        return "⚠️ 无法从私聊核验目标。请先在目标群/频道内把机器人设为管理员，再在群内发送 <code>/submit</code>；或使用公开的 <code>@username</code>。".into();
    };
    if !port.is_bot_admin(chat.chat_id).await || !port.is_user_admin(chat.chat_id, env.uid).await {
        return "⛔ 收录前置条件未满足：请先把机器人拉进群组/频道并设为管理员，再由群主或管理员提交。".into();
    }
    submit_inspected(env, &chat).await
}

async fn submit_inspected(env: &ActionEnv<'_>, chat: &InspectedChat) -> String {
    let Some(username) = chat.username.as_deref().map(str::trim).filter(|u| !u.is_empty()) else {
        return "⚠️ 该群组/频道没有公开用户名，暂不能加入日常采集队列。请先设置公开链接后再提交。".into();
    };
    if env.preview() {
        return format!("预览：将提交收录申请 <code>@{}</code>（未写库）", crate::view_support::html_escape(username));
    }
    let peer_id = sousou_core::peer_identity::peer_id_for_username(username);
    let full_collected = env.ctx.engine().storage.find_peer_by_username(username).await.ok().flatten()
        .is_some_and(|p| p.is_full_collected());
    if let Ok(Some(mut gs)) = env.ctx.engine().storage.get_group_settings(chat.chat_id).await {
        if !gs.bot_is_admin {
            gs.bot_is_admin = true;
            gs.collector_state = if full_collected { SubjectCollector::ACTIVE.to_string() } else { SubjectCollector::INACTIVE.to_string() };
            gs.collector_verified_at = Some(chrono::Utc::now());
            let _ = env.ctx.engine().storage.upsert_group_settings(&gs).await;
        }
    }
    let existing = env.ctx.engine().storage.get_admission_review_by_chat(peer_id).await.ok().flatten();
    if let Some(existing) = existing {
        if existing.flow_status == "approved" || !existing.tier.is_empty() {
            return "ℹ️ 该群组/频道已经收录，无需重复提交。".into();
        }
        if existing.flow_status == "pending_review" || existing.flow_status == "pending_rating" {
            return "⏳ 该群组/频道已提交收录申请，正在等待审核；期间请保持机器人为管理员。".into();
        }
    }
    let review = match env.ctx.engine().storage.upsert_admission_review(&AdmissionReview {
        id: 0,
        chat_id: peer_id,
        chat_username: Some(username.to_string()),
        chat_title: chat.title.clone(),
        kind: if chat.is_channel { "channel" } else { "group" }.to_string(),
        origin: "user_submit".to_string(),
        submitted_by: env.uid,
        member_count: chat.member_count,
        bot_admin: true,
        flow_status: "pending_review".to_string(),
        tier: String::new(), tier_since: None, review_note: String::new(),
        reviewed_by: None, reviewed_at: None, created_at: None, updated_at: None,
        source_bot_username: env.ctx.bot_username().to_string(),
        ai_result: serde_json::json!({}), human_result: serde_json::json!({}),
        snapshot: serde_json::json!({
            "channel": env.ctx.bot_username(), "source": env.uid,
            "kind": if chat.is_channel { "channel" } else { "group" },
            "chat_title": chat.title, "chat_username": username,
            "member_count": chat.member_count, "captured_at": chrono::Utc::now(),
        }),
    }).await {
        Ok(r) => r,
        Err(e) => return format!("⚠️ 写入审核队列失败：{}", crate::view_support::html_escape(&e.to_string())),
    };
    let queued = env.ctx.engine().storage.enqueue_crawl_task(
        SnowballTarget::PublicUsername(username.to_ascii_lowercase()).to_crawl_task("owner_submit", 90, Some(env.uid)),
    ).await.unwrap_or(false);
    format!(
        "✅ 已提交收录申请 <code>@{}</code>\n📥 已自动加入日常采集队列：{}\n🧾 审核编号：<code>#{}</code>\n审核通过后会按算法权重进入对应榜单。",
        crate::view_support::html_escape(username), if queued { "已入队" } else { "已在队列/索引中" }, review.id
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{ChannelOpsPort, RewardCheckPort};
    use crate::features::test_support::{test_ctx, NoReward};

    struct FakeChannels { admin: bool }
    #[async_trait::async_trait]
    impl ChannelOpsPort for FakeChannels {
        async fn inspect_chat(&self, chat_id: i64) -> Option<InspectedChat> {
            Some(InspectedChat { chat_id, title: "测试频道".into(), username: Some("testchan".into()), is_channel: true, member_count: 128 })
        }
        async fn resolve_public(&self, username: &str) -> Option<InspectedChat> {
            Some(InspectedChat { chat_id: -1001, title: "测试频道".into(), username: Some(username.trim_start_matches('@').into()), is_channel: true, member_count: 128 })
        }
        async fn is_bot_admin(&self, _chat_id: i64) -> bool { self.admin }
        async fn is_user_admin(&self, _chat_id: i64, _uid: i64) -> bool { self.admin }
    }

    fn env<'a>(ctx: &'a crate::handlers::BotRuntimeContext, reward: &'a dyn RewardCheckPort, channels: &'a dyn ChannelOpsPort) -> ActionEnv<'a> {
        ActionEnv { ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward, channel_ops: Some(channels) }
    }

    #[tokio::test]
    async fn submit_prompts_then_writes_admission_review_only_outside_preview() {
        let (ctx, storage) = test_ctx(false).await;
        let reward = NoReward;
        let channels = FakeChannels { admin: true };
        let environment = env(&ctx, &reward, &channels);
        let registry = crate::actions::registry();
        let out = registry.execute(SUBMIT_CREATE_ID, &environment, ActionInput::empty()).await;
        let ActionOutcome::Prompt(prompt) = out else { panic!("expected prompt, got {out:?}"); };
        let mut session = prompt.session;
        let out = registry.handle_input(&environment, &mut session, "@testchan").await;
        let ActionOutcome::Toast { text } = out else { panic!("expected toast, got {out:?}"); };
        assert!(text.contains("已提交收录申请"), "{text}");
        let peer_id = sousou_core::peer_identity::peer_id_for_username("testchan");
        assert!(storage.get_admission_review_by_chat(peer_id).await.unwrap().is_some());

        let (preview_ctx, preview_storage) = test_ctx(true).await;
        let preview_env = env(&preview_ctx, &reward, &channels);
        let out = registry.execute(SUBMIT_CREATE_ID, &preview_env, ActionInput::empty().with("target", "@otherchan")).await;
        let ActionOutcome::Toast { text } = out else { panic!("expected preview toast, got {out:?}"); };
        assert!(text.contains("预览"), "{text}");
        let other = sousou_core::peer_identity::peer_id_for_username("otherchan");
        assert!(preview_storage.get_admission_review_by_chat(other).await.unwrap().is_none());
    }
}
