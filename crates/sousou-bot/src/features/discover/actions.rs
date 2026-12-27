//! 发现页动作：分类查询、分类关键词、推荐查询。

use std::collections::BTreeMap;

use serde_json::Value;
use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract,
    ActionOutputField, ActionOutputKind, InputSource, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::ids::PageId;
use sousou_core::view::{ButtonSpec, PageView};
use sousou_core::HotWindow;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry, RefreshScope};

pub const CATEGORIES_QUERY_ID: &str = "discover.categories.query";
pub const CATEGORY_KEYWORDS_OPEN_ID: &str = "discover.category_keywords.open";
pub const RECOMMENDATIONS_QUERY_ID: &str = "discover.recommendations.query";
pub const RANDOM_REFRESH_ID: &str = "discover.random_refresh";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(categories_def(), categories_query);
    registry.register(open_def(), category_keywords_open);
    registry.register(recommendations_def(), recommendations_query);
    registry.register(random_refresh_def(), random_refresh);
}

fn categories_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(CATEGORIES_QUERY_ID), title: "查询发现分类".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![ActionInputField {
            key: "page".into(), label: "页码".into(), kind: ValueKind::Number,
            required: false, allowed_sources: vec![InputSource::Literal],
        }] },
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![
                ActionOutputField { key: "category_id".into(), label: "分类 ID".into(), kind: ValueKind::Text },
                ActionOutputField { key: "title".into(), label: "分类名".into(), kind: ValueKind::Text },
            ],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

fn open_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(CATEGORY_KEYWORDS_OPEN_ID), title: "打开分类关键词".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![ActionInputField {
            key: "category_id".into(), label: "分类 ID".into(), kind: ValueKind::Text,
            required: true, allowed_sources: vec![InputSource::CurrentItem, InputSource::Literal],
        }] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Template,
    }
}

fn recommendations_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(RECOMMENDATIONS_QUERY_ID), title: "查询推荐位".into(), description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![ActionOutputField { key: "title".into(), label: "标题".into(), kind: ValueKind::Text }],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

fn random_refresh_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(RANDOM_REFRESH_ID), title: "换一批".into(), description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract { kind: ActionOutputKind::None, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Template,
    }
}

fn categories_query<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        const PAGE_SIZE: usize = 27;
        let page = input.i64("page").unwrap_or(0).max(0) as usize;
        let data = sousou_core::queries::discover_categories(env.ctx.storage(), HotWindow::ThreeDays, 27).await;
        let total = data.categories.len();
        let start = page.saturating_mul(PAGE_SIZE);
        let end = (start + PAGE_SIZE).min(total);
        let mut rows = Vec::new();
        if start < total {
            for (offset, c) in data.categories[start..end].iter().enumerate() {
                rows.push(BTreeMap::from([
                    ("category_id".to_string(), Value::from((start + offset).to_string())),
                    ("title".to_string(), Value::from(format!("{} {}", c.emoji, c.name))),
                ]));
            }
        }
        let next_inputs = (end < total).then(|| {
            BTreeMap::from([("page".to_string(), Value::from((page + 1) as i64))])
        });
        ActionOutcome::Data { rows, next_inputs }
    })
}

fn parse_category_id(raw: Option<&str>) -> Option<Option<usize>> {
    match raw.map(str::trim) {
        Some("new") | Some("-1") | Some("") => Some(None),
        Some(s) => s.parse::<usize>().ok().map(Some),
        None => None,
    }
}

fn category_keywords_open<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(sel) = parse_category_id(input.str("category_id")) else {
            return ActionOutcome::Toast { text: "分类参数无效。".into() };
        };
        let data = sousou_core::queries::discover_categories(env.ctx.storage(), HotWindow::ThreeDays, 40).await;
        let title = match sel.and_then(|i| data.categories.get(i)) {
            Some(c) => format!("🧭 {} {}", c.emoji, c.name),
            None => "🔥 新热词".into(),
        };
        // A-3：复用已查好的 data（不再让 result_views 重复查询 engine）。
        let (text, words) = crate::result_views::discover::discover_keyword_text(&data, sel);
        if text.is_empty() {
            return ActionOutcome::Toast { text: "分类不存在或已下线。".into() };
        }
        let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
        let mut row: Vec<ButtonSpec> = Vec::new();
        for keyword in words.into_iter().take(12) {
            if let Some(url) = crate::links::search_intent_link(&*env.ctx, &keyword, "discover_category").await {
                row.push(ButtonSpec::url(keyword, url));
                if row.len() == 3 {
                    rows.push(std::mem::take(&mut row));
                }
            }
        }
        if !row.is_empty() { rows.push(row); }
        if let Some(origin_page_id) = env.origin_page_id {
            let back = crate::menu::runtime::page_callback(&PageId::new(origin_page_id));
            rows.push(vec![ButtonSpec::callback("返回发现", back)]);
        }
        ActionOutcome::Page(PageView::new(title, text).with_rows(rows))
    })
}

fn recommendations_query<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let round = crate::discover_more::current_discovery_round(&*env.ctx, env.uid).await;
        let (items, _) = crate::discover_more::recommendations_round(&*env.ctx, env.uid, round).await;
        let rows = items.into_iter().map(|item| {
            BTreeMap::from([("title".to_string(), Value::from(item.title))])
        }).collect();
        ActionOutcome::Data { rows, next_inputs: None }
    })
}

fn random_refresh<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        if !env.preview() {
            crate::discover_more::advance_discovery_round(&*env.ctx, env.uid).await;
        }
        ActionOutcome::Refresh {
            scope: RefreshScope::Region(None),
            inputs: BTreeMap::new(),
            text: None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{test_ctx, NoReward};
    fn env<'a>(ctx: &'a crate::context::BotRuntimeContext, reward: &'a dyn crate::actions::RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv { ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward, channel_ops: None }
    }
    #[tokio::test]
    async fn discover_queries_and_refresh_work() {
        let (ctx, _) = test_ctx(false).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::compose::registry();
        assert!(matches!(registry.execute(CATEGORIES_QUERY_ID, &environment, ActionInput::empty()).await, ActionOutcome::Data { .. }));
        assert!(matches!(registry.execute(RECOMMENDATIONS_QUERY_ID, &environment, ActionInput::empty()).await, ActionOutcome::Data { .. }));
        assert!(matches!(registry.execute(RANDOM_REFRESH_ID, &environment, ActionInput::empty()).await, ActionOutcome::Refresh { scope: RefreshScope::Region(None), .. }));
        let out = registry.execute(CATEGORY_KEYWORDS_OPEN_ID, &environment, ActionInput::empty().with("category_id", "new")).await;
        assert!(matches!(out, ActionOutcome::Page(_)));
    }
}
