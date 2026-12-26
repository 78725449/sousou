//! Report toggle and auto-self-recommend toggle actions.

use sousou_core::action::{
    ActionBindingMode,ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract};
use sousou_core::ids::ActionId;
use serde_json::json;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const REPORT_WEEKLY_TOGGLE_ID: &str = "me.report.weekly.toggle";
pub const AUTO_SELF_TOGGLE_ID: &str = "growth.auto_self.toggle";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(report_weekly_toggle_def(), report_weekly_toggle);
    registry.register(auto_self_toggle_def(), auto_self_toggle);
}

fn toggle_def(id: &str, title: &str) -> ActionDef {
    ActionDef {
        id: ActionId::new(id),
        title: title.into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract::default(),
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Direct,
    }
}

fn report_weekly_toggle_def() -> ActionDef {
    toggle_def(REPORT_WEEKLY_TOGGLE_ID, "切换群周报")
}

fn auto_self_toggle_def() -> ActionDef {
    toggle_def(AUTO_SELF_TOGGLE_ID, "切换自动自荐")
}

fn report_weekly_toggle<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let key = format!("weekly_report:{}", env.uid);
        let current = env
            .ctx
            .engine()
            .storage
            .get_setting(&key)
            .await
            .ok()
            .flatten()
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if env.preview() {
            return ActionOutcome::Toast {
                text: format!("预览：群周报将{}（未保存）", if current { "关闭" } else { "开启" }),
            };
        }
        let _ = env
            .ctx
            .engine()
            .storage
            .put_setting(&key, &json!(!current))
            .await;
        ActionOutcome::Refresh { scope: crate::actions::RefreshScope::Body, inputs: std::collections::BTreeMap::new(), text: None }
    })
}

fn auto_self_toggle<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let a = crate::queries::me_assets(&*env.ctx, env.uid).await;
        let mut target: Option<(i64, String)> = None;
        for g in &a.owned {
            if !super::growth_flag(&*env.ctx, g.chat_id, "self_recommend").await {
                target = Some((g.chat_id, g.chat_title.clone()));
                break;
            }
        }
        if target.is_none() {
            if let Some(g) = a.owned.first() {
                target = Some((g.chat_id, g.chat_title.clone()));
            }
        }
        let Some((chat_id, title)) = target else {
            return ActionOutcome::Toast { text: "暂无可设置的群组或频道。".into() };
        };
        let current = super::growth_flag(&*env.ctx, chat_id, "self_recommend").await;
        let next = !current;
        if env.preview() {
            return ActionOutcome::Toast {
                text: format!("预览：将{}「{}」的自动自荐（未保存）", if next { "开启" } else { "关闭" }, title),
            };
        }
        let ok = super::set_growth_flag(&*env.ctx, chat_id, "self_recommend", next).await;
        let message = if ok {
            if next {
                format!("✅ 已为「{title}」开启自动自荐")
            } else {
                format!("已关闭「{title}」的自动自荐")
            }
        } else {
            "自动自荐设置保存失败，请稍后重试。".into()
        };
        ActionOutcome::Refresh { scope: crate::actions::RefreshScope::Body, inputs: std::collections::BTreeMap::new(), text: Some(message) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::StorageRepository;
    use crate::features::test_support::{test_ctx, NoReward};

    fn env<'a>(ctx: &'a crate::handlers::BotRuntimeContext, reward: &'a dyn crate::actions::RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv { ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward, channel_ops: None }
    }

    #[tokio::test]
    async fn report_toggle_changes_setting_only_on_real_run() {
        let (ctx, storage) = test_ctx(false).await;
        let reward = NoReward;
        let real_env = env(&ctx, &reward);
        let out = crate::actions::registry().execute(REPORT_WEEKLY_TOGGLE_ID, &real_env, ActionInput::empty()).await;
        assert!(matches!(out, ActionOutcome::Refresh { .. }));
        assert_eq!(storage.get_setting("weekly_report:42").await.unwrap(), Some(json!(false)));

        let (preview_ctx, preview_storage) = test_ctx(true).await;
        let preview_env = env(&preview_ctx, &reward);
        let out = crate::actions::registry().execute(REPORT_WEEKLY_TOGGLE_ID, &preview_env, ActionInput::empty()).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
        assert_eq!(preview_storage.get_setting("weekly_report:42").await.unwrap(), None);
    }

    #[tokio::test]
    async fn auto_self_without_assets_reports_explicitly() {
        let (ctx, _) = test_ctx(false).await;
        let reward = NoReward;
        let real_env = env(&ctx, &reward);
        let out = crate::actions::registry().execute(AUTO_SELF_TOGGLE_ID, &real_env, ActionInput::empty()).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
    }
}
