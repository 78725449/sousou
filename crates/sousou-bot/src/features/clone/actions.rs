//! Bot 克隆域动作：克隆帮助、Token 输入。

use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract, ActionOutputKind,
};
use sousou_core::ids::ActionId;

use std::collections::BTreeMap;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionPrompt, ActionRegistry};

pub const CLONE_HELP_ID: &str = "bot.clone.help";
pub const CLONE_TOKEN_INPUT_ID: &str = "bot.clone.token_input";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(help_def(), help);
    registry.register_with_input(token_input_def(), token_input, Some(token_input_prompt));
}

fn help_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(CLONE_HELP_ID),
        title: "克隆帮助提示".into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Text,
            fields: vec![],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Direct,
    }
}

fn help<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let text = if env.ctx.owner_tg_uid().is_some() {
            "仅系统级 BOT 可以创建克隆机器人。"
        } else {
            "请按页面说明在 @BotFather 创建机器人，并把 BotFather 发来的消息转发到这里完成绑定。"
        };
        ActionOutcome::Text(text.into())
    })
}

fn token_input_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(CLONE_TOKEN_INPUT_ID),
        title: "等待克隆 Token".into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Text,
            fields: vec![],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn token_input<'a>(_env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        ActionOutcome::Text("请发送 @BotFather 给出的 Bot Token（或转发 BotFather 的整条消息）。".into())
    })
}

fn token_input_prompt<'a>(
    env: &'a ActionEnv<'a>,
    _session: &'a mut sousou_core::action::PendingActionSession,
    _text: &'a str,
) -> ActionFuture<'a> {
    Box::pin(async move {
        let prompt =
            crate::sub_bot::clone_prompt_text(env.ctx.brand(), env.ctx.bot_username());
        ActionOutcome::Prompt(ActionPrompt::new(
            prompt,
            CLONE_TOKEN_INPUT_ID,
            "token",
            BTreeMap::new(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{test_ctx, NoReward};

    #[tokio::test]
    async fn clone_help_respects_system_bot_scope() {
        let (ctx, _) = test_ctx(false).await;
        let reward = NoReward;
        let env = ActionEnv { ctx: &ctx, uid: 42, display_name: "t", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward: &reward, channel_ops: None };
        let out = crate::compose::registry().execute(CLONE_HELP_ID, &env, ActionInput::empty()).await;
        let ActionOutcome::Text(text) = out else { panic!("expected text, got {out:?}"); };
        assert!(text.contains("BotFather"));

        let mut child_ctx = ctx.clone();
        child_ctx.owner_tg_uid = Some(42);
        let child_env = ActionEnv { ctx: &child_ctx, uid: 42, display_name: "t", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward: &reward, channel_ops: None };
        let out = crate::compose::registry().execute(CLONE_HELP_ID, &child_env, ActionInput::empty()).await;
        let ActionOutcome::Text(text) = out else { panic!("expected text, got {out:?}"); };
        assert!(text.contains("仅系统级"));
    }
}
