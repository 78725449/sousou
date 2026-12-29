//! Atomic `report.create` action.

use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract,
    InputSource, ValueKind,
};
use sousou_core::ids::ActionId;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const REPORT_CREATE_ID: &str = "report.create";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(def(), report_create);
}

fn def() -> ActionDef {
    ActionDef {
        id: ActionId::new(REPORT_CREATE_ID),
        title: "创建举报".into(),
        description: String::new(),
        input: ActionInputSchema {
            fields: vec![
                ActionInputField { key: "target".into(), label: "举报对象".into(), kind: ValueKind::Text, required: true, allowed_sources: vec![InputSource::UserInput] },
                ActionInputField { key: "reason".into(), label: "举报原因".into(), kind: ValueKind::Text, required: false, allowed_sources: vec![InputSource::UserInput] },
            ],
        },
        output: ActionOutputContract::default(),
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Direct,
    }
}

/// 执行 `report.create`：`target` / `reason` 由 flow 的 `Ask` 步送进来。
///
/// 旧模型里这里返回 `ActionPrompt` 让动作自己收输入（`PendingActionSession`）；
/// 新模型输入归 flow（§13 会话只走 Session），缺 `target` 就如实报缺参。
fn report_create<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let command_args = input.str("command_args").unwrap_or("").trim();
        let (cmd_target, cmd_reason) = command_args
            .split_once(char::is_whitespace)
            .map(|(t, r)| (t.trim(), r.trim()))
            .unwrap_or((command_args, ""));
        let target = input.str("target").map(str::trim).filter(|s| !s.is_empty()).unwrap_or(cmd_target);
        if target.is_empty() {
            return ActionOutcome::Toast { text: "⚠️ 缺少举报对象：请在 /report 后按提示发送。".into() };
        }
        let reason = input.str("reason").map(str::trim).filter(|s| !s.is_empty()).unwrap_or(cmd_reason);
        ActionOutcome::Toast { text: create_report(env, target, reason).await }
    })
}

async fn create_report(env: &ActionEnv<'_>, target: &str, reason: &str) -> String {
    if env.preview() {
        return format!("预览：将提交举报对象 <code>{}</code>（未写库）", crate::view_support::html_escape(target));
    }
    match env.ctx.storage().create_report(Some(env.uid), target, reason).await {
        Ok(id) => format!("✅ 感谢反馈，举报 <code>#{id}</code> 已进入风控审核队列。"),
        Err(e) => {
            tracing::warn!("failed to store report: {e}");
            "⚠️ 举报暂时提交失败，请稍后重试。".to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use sousou_core::ModerationStore;
    use super::*;
    use crate::actions::RewardCheckPort;
    use crate::features::test_support::{test_ctx, NoReward};
    fn env<'a>(ctx: &'a crate::context::BotRuntimeContext, reward: &'a dyn RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv { ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward, channel_ops: None }
    }

    #[tokio::test]
    async fn report_prompts_then_stores_and_preview_does_not_write() {
        let (ctx, storage) = test_ctx(false).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::compose::registry();
        // 缺 target → 报缺参（不再返回 Prompt 让动作自收输入）
        let out = registry.execute(REPORT_CREATE_ID, &environment, ActionInput::empty()).await;
        let ActionOutcome::Toast { text } = out else { panic!("expected toast, got {out:?}"); };
        assert!(text.contains("缺少举报对象"), "{text}");

        // flow 的 Ask 步送来的 target/reason 直接可用
        let out = registry
            .execute(REPORT_CREATE_ID, &environment, ActionInput::empty().with("target", "@badchan").with("reason", "广告刷屏"))
            .await;
        let ActionOutcome::Toast { text } = out else { panic!("expected toast, got {out:?}"); };
        assert!(text.contains("感谢反馈"), "{text}");
        assert_eq!(storage.list_reports(None, 10).await.unwrap().len(), 1);

        let (preview_ctx, preview_storage) = test_ctx(true).await;
        let preview_env = env(&preview_ctx, &reward);
        let out = registry
            .execute(REPORT_CREATE_ID, &preview_env, ActionInput::empty().with("target", "@badchan").with("reason", "测试"))
            .await;
        let ActionOutcome::Toast { text } = out else { panic!("expected preview toast, got {out:?}"); };
        assert!(text.contains("预览"), "{text}");
        assert!(preview_storage.list_reports(None, 10).await.unwrap().is_empty());
    }
}
