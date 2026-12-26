//! System-level actions that operate on generic runtime state.

use sousou_core::action::{
    ActionBindingMode,ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract};
use sousou_core::ids::ActionId;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const CANCEL_INPUT_ID: &str = "system.cancel_input";
pub const VIEW_REFRESH_ID: &str = "view.refresh";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(cancel_input_def(), cancel_input);
    registry.register(view_refresh_def(), view_refresh);
}

fn cancel_input_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(CANCEL_INPUT_ID),
        title: "取消当前输入".into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract::default(),
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn cancel_input<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let prompt_id = env.ctx.action_sessions().get(env.uid)
            .map(|s| s.session.prompt_message_id)
            .filter(|id| *id > 0);
        env.ctx.action_sessions().remove(env.uid);
        if env.preview() {
            return ActionOutcome::Ack;
        }
        let text = "已取消当前输入。".to_string();
        match prompt_id {
            Some(prompt_id) => ActionOutcome::EditPromptText { prompt_id, text },
            None => ActionOutcome::Text("当前没有待取消的输入。".into()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_action_def_is_valid() {
        let def = cancel_input_def();
        assert!(def.validate().is_empty());
        assert_eq!(def.id.as_str(), CANCEL_INPUT_ID);
    }
}



fn view_refresh_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(VIEW_REFRESH_ID), title: "刷新当前页".into(), description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract::default(),
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Direct,
    }
}

fn view_refresh<'a>(_env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        ActionOutcome::Refresh { scope: crate::actions::RefreshScope::Body, inputs: std::collections::BTreeMap::new(), text: None }
    })
}
