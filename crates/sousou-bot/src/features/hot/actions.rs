//! Atomic hot-search query action.

use std::collections::BTreeMap;

use serde_json::Value;
use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract,
    ActionOutputField, ActionOutputKind, InputSource, SelectOption, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::HotWindow;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const KEYWORDS_QUERY_ID: &str = "hot.keywords.query";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(keywords_query_def(), keywords_query);
}

fn window_options() -> Vec<SelectOption> {
    vec![
        SelectOption { value: "today".into(), label: "今天".into() },
        SelectOption { value: "3d".into(), label: "近三天".into() },
        SelectOption { value: "7d".into(), label: "近七天".into() },
        SelectOption { value: "30d".into(), label: "近一月".into() },
        SelectOption { value: "90d".into(), label: "近三月".into() },
    ]
}

fn keywords_query_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(KEYWORDS_QUERY_ID),
        title: "查询热搜词".into(),
        description: String::new(),
        input: ActionInputSchema {
            fields: vec![ActionInputField {
                key: "window".into(), label: "时间窗".into(),
                kind: ValueKind::Select { options: window_options() },
                required: false,
                allowed_sources: vec![InputSource::Literal],
            }],
        },
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![
                ActionOutputField { key: "keyword".into(), label: "关键词".into(), kind: ValueKind::Text },
                ActionOutputField { key: "rank".into(), label: "名次".into(), kind: ValueKind::Number },
            ],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

fn keywords_query<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let window = input.str("window").and_then(HotWindow::from_code).unwrap_or(HotWindow::DEFAULT);
        let data = crate::queries::hot_keywords(env.ctx.engine().as_ref(), window, 40).await;
        let rows = data.keywords.into_iter().enumerate().map(|(idx, item)| {
            BTreeMap::from([
                ("keyword".to_string(), Value::from(item.keyword)),
                ("rank".to_string(), Value::from((idx + 1) as i64)),
            ])
        }).collect();
        ActionOutcome::Data { rows, next_inputs: None }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{test_ctx, NoReward};

    fn env<'a>(ctx: &'a crate::handlers::BotRuntimeContext, reward: &'a dyn crate::actions::RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv { ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward, channel_ops: None }
    }

    #[tokio::test]
    async fn hot_query_reads_each_declared_window() {
        let (ctx, _) = test_ctx(false).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::actions::registry();
        for window in ["today", "3d", "7d", "30d", "90d"] {
            let out = registry.execute(KEYWORDS_QUERY_ID, &environment, ActionInput::empty().with("window", window)).await;
            assert!(matches!(out, ActionOutcome::Data { .. }), "{window}: {out:?}");
        }
    }
}
