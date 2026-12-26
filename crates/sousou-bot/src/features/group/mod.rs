//! Group/channel settings, moderation and member utility actions.

pub mod member;
pub mod moderation;

use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract,
    ActionOutputKind, InputSource, SelectOption, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::GroupSettings;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const SETTINGS_OPEN_ID: &str = "group.settings.open";
pub const SETTINGS_TOGGLE_ID: &str = "group.settings.toggle";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(open_def(), settings_open);
    registry.register(toggle_def(), settings_toggle);
    moderation::register(registry);
    member::register(registry);
}

fn open_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(SETTINGS_OPEN_ID),
        title: "打开当前群设置".into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Direct,
    }
}

fn toggle_def() -> ActionDef {
    let options = ["search", "trigger", "index", "safe", "captcha", "welcome"]
        .iter().map(|v| SelectOption {
            value: (*v).into(),
            label: match *v { "search" => "群内搜索", "trigger" => "触发方式", "index" => "公开收录", "safe" => "安全模式", "captcha" => "入群验证", _ => "欢迎消息" }.into(),
        }).collect();
    ActionDef {
        id: ActionId::new(SETTINGS_TOGGLE_ID),
        title: "修改群设置".into(),
        description: String::new(),
        input: ActionInputSchema { fields: vec![
            ActionInputField {
                key: "chat_id".into(), label: "群组 ID".into(), kind: ValueKind::Number,
                required: false, allowed_sources: vec![InputSource::Literal],
            },
            ActionInputField {
                key: "setting".into(), label: "设置项".into(),
                kind: ValueKind::Select { options }, required: true,
                allowed_sources: vec![InputSource::Literal],
            },
        ] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn settings_open<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = env.chat_id else { return ActionOutcome::Toast { text: "当前不在群聊中。".into() }; };
        let allowed = match env.channel_ops {
            Some(port) => port.is_user_admin(chat_id, env.uid).await,
            None => false,
        };
        if !allowed {
            return ActionOutcome::Toast { text: "只有群主或管理员可以查看群设置。".into() };
        }
        let Ok(Some(gs)) = env.ctx.engine().storage.get_group_settings(chat_id).await else {
            return ActionOutcome::Toast { text: "本群尚未配置群管设置。".into() };
        };
        ActionOutcome::Page(crate::result_views::group::render_group_config_page(&*env.ctx, &gs))
    })
}

fn settings_toggle<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = input.i64("chat_id").or(env.chat_id) else {
            return ActionOutcome::Toast { text: "当前不在群聊中。".into() };
        };
        let Some(setting) = input.str("setting") else {
            return ActionOutcome::Toast { text: "设置项无效。".into() };
        };
        let allowed = match env.channel_ops {
            Some(port) => port.is_user_admin(chat_id, env.uid).await,
            None => false,
        };
        if !allowed {
            return ActionOutcome::Toast { text: "只有群主或管理员可以修改设置。".into() };
        }
        let Ok(Some(mut gs)) = env.ctx.engine().storage.get_group_settings(chat_id).await else {
            return ActionOutcome::Toast { text: "本群尚未配置群管设置。".into() };
        };
        let changed = apply_setting_action(&mut gs, setting);
        if !changed { return ActionOutcome::Toast { text: "该设置项无需修改。".into() }; }
        if env.preview() { return ActionOutcome::Toast { text: "预览：群设置已变更（未保存）。".into() }; }
        if let Err(e) = env.ctx.engine().storage.upsert_group_settings(&gs).await {
            return ActionOutcome::Toast { text: format!("保存群设置失败：{e}") };
        }
        ActionOutcome::Page(crate::result_views::group::render_group_config_page(&*env.ctx, &gs))
    })
}

/// 写群设置（唯一写入口；handlers 与 actions 都走这里，§4.7 第 4 条）。
///
/// 返回 `false` 表示持久化失败（错误不再向上抛，调用方按 bool 判断即可）。
pub async fn save_group_settings(
    storage: &dyn sousou_core::StorageRepository,
    gs: &GroupSettings,
) -> bool {
    storage.upsert_group_settings(gs).await.is_ok()
}

/// 只改内存中的设置对象，持久化与 Telegram 呈现由调用方负责。
pub(crate) fn apply_setting_action(gs: &mut GroupSettings, action: &str) -> bool {
    match action {
        "view" => return false,
        "search" => gs.search_enabled = !gs.search_enabled,
        "trigger" => {
            gs.trigger_mode = if gs.trigger_mode == "prefix" {
                "all".to_string()
            } else {
                "prefix".to_string()
            }
        }
        "index" => gs.allow_public_index = !gs.allow_public_index,
        "safe" => gs.safe_mode = !gs.safe_mode,
        "captcha" => gs.captcha_enabled = !gs.captcha_enabled,
        "welcome" => {
            if gs.welcome_config.is_some() {
                gs.welcome_config = None;
            } else {
                gs.welcome_config = Some(serde_json::json!({
                    "text": "欢迎加入本群！请先阅读群规，友好交流。",
                    "delete_after_secs": 60
                }));
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn group_setting_actions_are_registered() {
        let registry = crate::actions::build_registry();
        assert!(registry.contains(SETTINGS_OPEN_ID));
        assert!(registry.contains(SETTINGS_TOGGLE_ID));
    }

    #[test]
    fn setting_actions_toggle_expected_fields() {
            let mut gs: GroupSettings = serde_json::from_value(serde_json::json!({
                "chat_id": -100123,
                "chat_title": "测试群",
                "chat_username": null,
                "owner_tg_uid": 1,
                "trigger_mode": "all",
                "auto_delete_secs": 0,
                "allow_public_index": true,
                "safe_mode": false
            }))
            .unwrap();
            let before_search = gs.search_enabled;
            assert!(apply_setting_action(&mut gs, "search"));
            assert_eq!(gs.search_enabled, !before_search);
            assert!(apply_setting_action(&mut gs, "trigger"));
            assert_eq!(gs.trigger_mode, "prefix");
            assert!(!apply_setting_action(&mut gs, "view"));
            assert!(!apply_setting_action(&mut gs, "unknown"));
            assert!(apply_setting_action(&mut gs, "welcome"));
            assert!(gs.welcome_config.is_some());
            assert!(apply_setting_action(&mut gs, "welcome"));
            assert!(gs.welcome_config.is_none());
        }
}
