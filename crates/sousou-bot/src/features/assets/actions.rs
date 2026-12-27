//! 资产域动作：群组/频道列表、资产明细打开。

use std::collections::BTreeMap;

use serde_json::Value;
use sousou_core::action::{
    ActionBindingMode, ActionDef, ActionEffect, ActionInputField, ActionInputSchema,
    ActionOutputContract, ActionOutputField, ActionOutputKind, InputSource, ValueKind,
};
use sousou_core::ids::ActionId;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const GROUP_LIST_ID: &str = "assets.group.list";
pub const CHANNEL_LIST_ID: &str = "assets.channel.list";
pub const ASSET_OPEN_ID: &str = "assets.asset.open";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(list_def(GROUP_LIST_ID, "查询群组资产", "群 ID"), group_list);
    registry.register(list_def(CHANNEL_LIST_ID, "查询频道资产", "频道 ID"), channel_list);
    registry.register(open_def(), asset_open);
}

fn list_def(id: &str, title: &str, id_label: &str) -> ActionDef {
    ActionDef {
        id: ActionId::new(id),
        title: title.into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![
                ActionOutputField { key: "chat_id".into(), label: id_label.into(), kind: ValueKind::Number },
                ActionOutputField { key: "title".into(), label: "名称".into(), kind: ValueKind::Text },
                ActionOutputField { key: "url".into(), label: "链接".into(), kind: ValueKind::Text },
            ],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

fn open_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ASSET_OPEN_ID),
        title: "打开群/频道资产".into(),
        description: String::new(),
        input: ActionInputSchema { fields: vec![ActionInputField {
            key: "chat_id".into(),
            label: "会话 ID".into(),
            kind: ValueKind::Number,
            required: true,
            allowed_sources: vec![InputSource::CurrentItem, InputSource::Literal],
        }] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Template,
    }
}

fn rows_from(list: Vec<sousou_core::GroupSettings>) -> ActionOutcome {
    let rows = list.into_iter().map(|g| {
        let url = g.chat_username.as_deref().map(|u| format!("https://t.me/{u}")).unwrap_or_default();
        BTreeMap::from([
            ("chat_id".to_string(), Value::from(g.chat_id)),
            ("title".to_string(), Value::from(g.chat_title)),
            ("url".to_string(), Value::from(url)),
        ])
    }).collect();
    ActionOutcome::Data { rows, next_inputs: None }
}

fn group_list<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let assets = crate::queries::me_assets(&*env.ctx, env.uid).await;
        rows_from(assets.groups)
    })
}

fn channel_list<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let assets = crate::queries::me_assets(&*env.ctx, env.uid).await;
        rows_from(assets.channels)
    })
}

fn asset_open<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(chat_id) = input.i64("chat_id") else {
            return ActionOutcome::Toast { text: "资产参数无效。".into() };
        };
        let Some(gs) = env.ctx.storage().get_group_settings(chat_id).await.ok().flatten() else {
            return ActionOutcome::Toast { text: "群组/频道资产不存在或无权查看。".into() };
        };
        let is_admin = match env.channel_ops {
            Some(port) => port.is_user_admin(chat_id, env.uid).await,
            None => false,
        };
        if gs.owner_tg_uid != env.uid && !is_admin {
            return ActionOutcome::Toast { text: "群组/频道资产不存在或无权查看。".into() };
        }
        ActionOutcome::Page(crate::result_views::group::render_group_config_page(&*env.ctx, &gs))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{test_ctx, NoReward};

    fn env<'a>(ctx: &'a crate::context::BotRuntimeContext, reward: &'a dyn crate::actions::RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv {
            ctx,
            uid: 42,
            display_name: "tester",
            chat_id: Some(42),
            in_private_chat: true,
            page_id: None,
            button_id: None,
            origin_page_id: None,
            origin_region_key: None,
            message_id: None,
            reply_to_message_id: None,
            reply_to_user_id: None,
            moderation: None,
            reward,
            channel_ops: None,
        }
    }

    #[tokio::test]
    async fn asset_lists_return_data_and_missing_open_is_explicit() {
        let (ctx, _) = test_ctx(false).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::compose::registry();
        assert!(matches!(registry.execute(GROUP_LIST_ID, &environment, ActionInput::empty()).await, ActionOutcome::Data { .. }));
        assert!(matches!(registry.execute(CHANNEL_LIST_ID, &environment, ActionInput::empty()).await, ActionOutcome::Data { .. }));
        assert!(matches!(registry.execute(ASSET_OPEN_ID, &environment, ActionInput::empty().with("chat_id", 999_i64)).await, ActionOutcome::Toast { .. }));
    }
}
