//! 搜索域动作：搜索、主体查看、教程搜索影片（action ID 不变）。

use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract,
    ActionOutputKind, InputSource, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::*;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const SEARCH_QUERY_ID: &str = "search.query";
pub const PEER_VIEW_ID: &str = "search.peer.view";
/// 搜索教程：固定关键词「电影」的搜索（原 `features/help`，见 §5.3 T1：与 search 同一概念）。
pub const TUTORIAL_SEARCH_MOVIE_ID: &str = "help.tutorial.search_movie";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(def(), search_query);
    registry.register(peer_def(), peer_view);
    registry.register(tutorial_def(), tutorial_search_movie);
}

fn def() -> ActionDef {
    ActionDef {
        id: ActionId::new(SEARCH_QUERY_ID), title: "搜索关键词".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![ActionInputField {
            key: "keyword".into(), label: "关键词".into(), kind: ValueKind::Text,
            required: true, allowed_sources: vec![InputSource::CurrentItem, InputSource::UserInput],
        }] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Template,
    }
}

pub(crate) async fn search_page_outcome(env: &ActionEnv<'_>, keyword: &str) -> ActionOutcome {
    let keyword = keyword.trim();
    if keyword.is_empty() { return ActionOutcome::Toast { text: "请输入关键词。".into() }; }
    let actor = ActorContext {
        tg_user_id: Some(env.uid),
        identity_source: if env.preview() { IdentitySource::SystemPreview } else { IdentitySource::BotApi },
        bot_id: env.ctx.bot_id(),
        bot_username: env.ctx.bot_username().to_string(),
        chat_id: env.chat_id,
        chat_type: if env.in_private_chat { ChatKind::Private } else { ChatKind::Group },
        entry_kind: if env.preview() { EntryKind::AdminPreview } else { EntryKind::Menu },
        display_name: env.display_name.to_string(),
    };
    let opts = crate::features::search::service::SearchOptions {
        chat_id: env.chat_id,
        chat_title: if env.in_private_chat { "私聊".into() } else { env.display_name.to_string() },
        user_name: env.display_name.to_string(),
        source_group_id: if env.in_private_chat { None } else { env.chat_id },
        initial_token: None,
        create_task: false,
        record_search_log: !env.preview(),
        group_context: !env.in_private_chat,
    };
    match crate::features::search::service::execute(&*env.ctx, &actor, keyword, opts).await {
        crate::features::search::service::SearchOutcome::Page { page, .. } => ActionOutcome::Page(page),
        crate::features::search::service::SearchOutcome::SafetyBlocked { .. } => {
            ActionOutcome::Toast { text: "⛔ 查询包含平台违禁红线词汇，已拦截。".into() }
        }
        crate::features::search::service::SearchOutcome::Error { message, .. } => {
            ActionOutcome::Toast { text: format!("搜索失败：{message}") }
        }
    }
}

fn peer_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(PEER_VIEW_ID), title: "查看搜索主体详情".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![
            ActionInputField {
                key: "peer_id".into(), label: "主体 ID".into(), kind: ValueKind::Number,
                required: true, allowed_sources: vec![InputSource::CurrentItem, InputSource::Literal],
            },
            ActionInputField {
                key: "qid".into(), label: "搜索会话".into(), kind: ValueKind::Text,
                required: false, allowed_sources: vec![InputSource::Literal],
            },
        ] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn peer_view<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(peer_id) = input.i64("peer_id") else { return ActionOutcome::Toast { text: "主体参数无效。".into() }; };
        let qid = input.str("qid").unwrap_or("");
        // A-3：数据在 action 层取（经 CapabilityContext 窄端口），视图只做呈现。
        let Ok(card) = env.ctx.build_peer_preview_for(peer_id, env.ctx.profile_mode()).await else {
            return ActionOutcome::Toast { text: "该主体详情暂不可用。".into() };
        };
        ActionOutcome::Page(crate::result_views::search::render_peer_view(&card, &qid))
    })
}

fn search_query<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let keyword = input.str("keyword")
            .filter(|v| !v.trim().is_empty())
            .or_else(|| input.str("command_args"))
            .unwrap_or("");
        search_page_outcome(env, keyword).await
    })
}

fn tutorial_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(TUTORIAL_SEARCH_MOVIE_ID), title: "搜索教程：电影".into(), description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Direct,
    }
}

fn tutorial_search_movie<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move { search_page_outcome(env, "电影").await })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{test_ctx, NoReward};
    fn env<'a>(ctx: &'a crate::context::BotRuntimeContext, reward: &'a dyn crate::actions::RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv { ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward, channel_ops: None }
    }
    #[tokio::test]
    async fn empty_search_is_rejected_and_query_returns_page() {
        let (ctx, _) = test_ctx(true).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::compose::registry();
        assert!(matches!(registry.execute(SEARCH_QUERY_ID, &environment, ActionInput::empty()).await, ActionOutcome::Toast { .. }));
        let out = registry.execute(SEARCH_QUERY_ID, &environment, ActionInput::empty().with("keyword", "测试")).await;
        assert!(matches!(out, ActionOutcome::Page(_)), "{out:?}");
    }
}
