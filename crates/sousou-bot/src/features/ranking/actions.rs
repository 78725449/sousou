//! Ranking read query: one atomic action for every board view.

use std::collections::BTreeMap;

use serde_json::Value;
use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract,
    ActionOutputField, ActionOutputKind, InputSource, SelectOption, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::content_boards::build_content_boards;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const ENTRIES_QUERY_ID: &str = "ranking.entries.query";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(entries_def(), entries_query);
}

fn select(key: &str, label: &str, values: &[(&str, &str)]) -> ActionInputField {
    ActionInputField {
        key: key.into(), label: label.into(),
        kind: ValueKind::Select {
            options: values.iter().map(|(v, l)| SelectOption { value: (*v).into(), label: (*l).into() }).collect(),
        },
        required: false,
        allowed_sources: vec![InputSource::Literal],
    }
}

fn entries_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ENTRIES_QUERY_ID),
        title: "查询榜单条目".into(),
        description: String::new(),
        input: ActionInputSchema {
            fields: vec![
                select("board", "榜单", &[("newcomer", "新秀榜"), ("channel", "频道榜"), ("group", "群组榜"), ("video", "内容榜")]),
                select("sub", "内容子榜", &[("all", "全部"), ("video", "视频"), ("photo", "图片"), ("music", "音乐"), ("message", "消息"), ("file", "文件")]),
                select("sort", "排序", &[("rel", "综合"), ("new", "最新")]),
                ActionInputField {
                    key: "minor".into(), label: "过滤".into(), kind: ValueKind::Bool,
                    required: false, allowed_sources: vec![InputSource::Literal],
                },
                ActionInputField {
                    key: "page".into(), label: "页码".into(), kind: ValueKind::Number,
                    required: false, allowed_sources: vec![InputSource::Literal],
                },
            ],
        },
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![ActionOutputField { key: "title".into(), label: "榜单".into(), kind: ValueKind::Text }],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

fn entries_query<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let board = input.str("board").unwrap_or("newcomer");
        let sub = input.str("sub").unwrap_or("all");
        let sort = input.str("sort").unwrap_or("rel");
        let minor = input.bool("minor").unwrap_or(false);
        let page = input.i64("page").unwrap_or(1).max(1) as usize;
        // 数据获取留在 action 层；result_views 只做纯渲染（docs/backend-layering-contract.md §4.7）。
        let defs = env.ctx.engine().storage.list_ranking_defs().await.unwrap_or_default();
        let items: Vec<Value> = if board == "video" {
            build_content_boards(env.ctx.engine().storage.as_ref()).await
                .get(sub).and_then(|v| v.as_array().cloned()).unwrap_or_default()
        } else {
            env.ctx.engine().storage.get_ranking_snapshot(board).await.ok().flatten()
                .and_then(|s| s.items.as_array().cloned()).unwrap_or_default()
        };
        let (text, has_more) = crate::result_views::ranking::ranking_text(
            &defs,
            items,
            board,
            sub,
            sort,
            minor,
            page,
        );
        let next_inputs = has_more.then(|| BTreeMap::from([
            ("board".to_string(), Value::from(board.to_string())),
            ("sub".to_string(), Value::from(sub.to_string())),
            ("sort".to_string(), Value::from(sort.to_string())),
            ("minor".to_string(), Value::from(minor)),
            ("page".to_string(), Value::from((page + 1) as i64)),
        ]));
        ActionOutcome::Data {
            rows: vec![BTreeMap::from([("title".to_string(), Value::from(text))])],
            next_inputs,
        }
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
    async fn ranking_query_handles_all_declared_boards() {
        let (ctx, _) = test_ctx(false).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::actions::registry();
        for board in ["newcomer", "channel", "group", "video"] {
            let out = registry.execute(ENTRIES_QUERY_ID, &environment,
                ActionInput::empty().with("board", board).with("page", 1_i64)).await;
            assert!(matches!(out, ActionOutcome::Data { .. }), "{board}: {out:?}");
        }
    }
}
