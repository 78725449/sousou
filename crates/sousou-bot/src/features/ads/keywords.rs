//! 广告关键词类动作：热词 / 到期 / 查看 / 报价 / 购买 / 到期提醒。


use std::collections::BTreeMap;
use chrono::Utc;
use serde_json::Value;
use sousou_core::action::{
    ActionBindingMode, ActionDef, ActionEffect, ActionInputField, ActionInputSchema,
    ActionOutputContract, ActionOutputField, ActionOutputKind, InputSource, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::*;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome};

use super::{
    number_input, text_input, KEYWORD_BUY_ID, KEYWORD_EXPIRING_QUERY_ID, KEYWORD_HOT_QUERY_ID,
    KEYWORD_QUOTE_ID, KEYWORD_REMINDER_SET_ID, KEYWORD_VIEW_ID,
};
use super::orders::pay_ad_order_outcome;

pub(super) fn keyword_hot_query_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(KEYWORD_HOT_QUERY_ID), title: "查询热门广告关键词".into(), description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![ActionOutputField { key: "keyword".into(), label: "关键词".into(), kind: ValueKind::Text }],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

pub(super) fn keyword_expiring_query_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(KEYWORD_EXPIRING_QUERY_ID), title: "查询到期关键词".into(), description: String::new(),
        input: ActionInputSchema::default(),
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

pub(super) fn keyword_view_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(KEYWORD_VIEW_ID), title: "查看关键词广告".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![
            text_input("keyword", "关键词", false, &[InputSource::CurrentItem, InputSource::Literal]),
            text_input("keyword_token", "关键词令牌", false, &[InputSource::Literal]),
        ] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Template,
    }
}

pub(super) fn keyword_quote_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(KEYWORD_QUOTE_ID), title: "关键词广告报价".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![
            text_input("keyword", "关键词", false, &[InputSource::CurrentItem, InputSource::Literal, InputSource::UserInput]),
            text_input("keyword_token", "关键词令牌", false, &[InputSource::Literal]),
            number_input("rank", "名次", true, &[InputSource::CurrentItem, InputSource::Literal, InputSource::UserInput]),
        ] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Internal,
    }
}

pub(super) fn keyword_buy_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(KEYWORD_BUY_ID), title: "购买关键词广告".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![number_input("order_id", "订单 ID", true, &[InputSource::CurrentItem, InputSource::Literal])] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Payment,
        binding_mode: ActionBindingMode::Internal,
    }
}

pub(super) fn keyword_reminder_set_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(KEYWORD_REMINDER_SET_ID), title: "设置关键词到期提醒".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![
            text_input("keyword", "关键词", false, &[InputSource::CurrentItem, InputSource::Literal]),
            text_input("keyword_token", "关键词令牌", false, &[InputSource::Literal]),
            number_input("rank", "名次", true, &[InputSource::CurrentItem, InputSource::Literal]),
            ActionInputField { key: "enabled".into(), label: "启用提醒".into(), kind: ValueKind::Bool, required: true, allowed_sources: vec![InputSource::Literal, InputSource::UserInput] },
        ] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Internal,
    }
}

pub(super) fn keyword_hot_query<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let data = sousou_core::queries::hot_keywords(env.ctx.storage(), HotWindow::SevenDays, 10).await;
        let rows = data.keywords.into_iter().map(|item| {
            BTreeMap::from([("keyword".to_string(), Value::from(item.keyword))])
        }).collect();
        ActionOutcome::Data { rows, next_inputs: None }
    })
}

pub(super) fn keyword_expiring_query<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let orders = expiring_keyword_rank_orders(env.ctx.storage(), Utc::now(), 7).await.unwrap_or_default();
        let mut seen = std::collections::HashSet::new();
        let mut rows = Vec::new();
        for order in orders {
            let rank = order.rank_position.unwrap_or(0);
            if !seen.insert((order.keyword.to_lowercase(), rank)) { continue; }
            rows.push(BTreeMap::from([
                ("keyword".to_string(), Value::from(order.keyword)),
                ("rank".to_string(), Value::from(rank)),
            ]));
            if rows.len() >= 6 { break; }
        }
        ActionOutcome::Data { rows, next_inputs: None }
    })
}

async fn keyword_from_input(env: &ActionEnv<'_>, input: &ActionInput) -> Option<String> {
    if let Some(keyword) = input.str("keyword").map(str::trim).filter(|s| !s.is_empty()) {
        return Some(keyword.to_string());
    }
    let token = input.str("keyword_token").map(str::trim).filter(|s| !s.is_empty())?;
    env.ctx.storage().get_query_token(token).await.ok().flatten()
}


/// 写关键词按钮令牌：为主关键词与同分类热搜词逐个写入 `query_tokens`（action 层写入口，
/// 视图层不碰 storage，见 §4.7）。2026-12-28 从 `result_views::ads` 挪到动作层。
pub(crate) async fn store_keyword_tokens(
    storage: &dyn StorageRepository,
    board: &KeywordRankBoard,
) -> crate::result_views::ads::KeywordButtonTokens {
    let mut keyword_token = None;
    let token = crate::view_support::query_token(&board.keyword);
    if storage.put_query_token(&token, &board.keyword).await.is_ok() {
        keyword_token = Some(token);
    }
    let mut related = Vec::with_capacity(board.related.len());
    for (kw, _) in &board.related {
        let token = crate::view_support::query_token(kw);
        let ok = storage.put_query_token(&token, kw).await.is_ok();
        related.push(if ok { Some(token) } else { None });
    }
    crate::result_views::ads::KeywordButtonTokens { keyword: keyword_token, related }
}

/// 关键词排名页的数据准备：action 层查好 slot / board / 按钮令牌，
/// `result_views::ads::keyword_rank_*_view` 只做纯呈现（§4.7）。
async fn keyword_rank_page_inputs(
    env: &ActionEnv<'_>,
    keyword: &str,
) -> (
    Option<AdSlot>,
    std::result::Result<KeywordRankBoard, String>,
    crate::result_views::ads::KeywordButtonTokens,
) {
    let slot = primary_keyword_rank_slot(env.ctx.storage()).await.ok().flatten();
    let board = match &slot {
        Some(slot) if slot.enabled => {
            build_keyword_rank_board(env.ctx.storage(), slot, keyword, Some(env.uid), Utc::now())
                .await
                .map_err(|e| e.to_string())
        }
        Some(_) => Err(String::new()),
        None => Err(String::new()),
    };
    let tokens = match &board {
        Ok(board) => store_keyword_tokens(env.ctx.storage(), board).await,
        Err(_) => crate::result_views::ads::KeywordButtonTokens { keyword: None, related: Vec::new() },
    };
    (slot, board, tokens)
}

pub(super) fn keyword_view<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(keyword) = keyword_from_input(env, &input).await else {
            return ActionOutcome::Notice { text: "请提供关键词。".into() };
        };
        let (slot, board, tokens) = keyword_rank_page_inputs(env, &keyword).await;
        ActionOutcome::Page(crate::result_views::ads::keyword_rank_result_view(&keyword, slot.as_ref(), board, &tokens))
    })
}

pub(super) fn keyword_quote<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(keyword) = keyword_from_input(env, &input).await else {
            return ActionOutcome::Notice { text: "关键词不能为空。".into() };
        };
        let Some(rank) = input.i64("rank").and_then(|v| i32::try_from(v).ok()) else {
            return ActionOutcome::Notice { text: "名次参数无效。".into() };
        };
        if env.preview() {
            return ActionOutcome::Notice { text: format!("预览：将查询「{keyword}」第 {rank} 名报价（未创建订单）") };
        }
        let Some(slot) = primary_keyword_rank_slot(env.ctx.storage()).await.ok().flatten() else {
            return ActionOutcome::Notice { text: "关键词排名广告暂未配置。".into() };
        };
        match quote_keyword_rank_order(env.ctx.storage(), &slot, env.uid, &keyword, rank, Utc::now()).await {
            Ok(order) => {
                // 视图层不读 storage：由 action 层重新读回订单再交给纯呈现函数。
                let order = env.ctx.storage().get_ad_order(order.id).await.ok().flatten()
                    .filter(|o| o.owner_tg_uid == env.uid && o.kind == AD_KIND_KEYWORD_RANK);
                match order {
                    Some(order) => ActionOutcome::Page(crate::result_views::ads::keyword_rank_quote_view(order)),
                    None => ActionOutcome::Notice { text: "订单不存在或无权查看。".into() },
                }
            }
            Err(e) => ActionOutcome::Notice { text: format!("无法报价：{e}") },
        }
    })
}

pub(super) fn keyword_reminder_set<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(keyword) = keyword_from_input(env, &input).await else {
            return ActionOutcome::Notice { text: "关键词不能为空。".into() };
        };
        let Some(rank) = input.i64("rank").and_then(|v| i32::try_from(v).ok()) else {
            return ActionOutcome::Notice { text: "名次参数无效。".into() };
        };
        let Some(enabled) = input.bool("enabled") else {
            return ActionOutcome::Notice { text: "提醒开关参数无效。".into() };
        };
        if env.preview() {
            return ActionOutcome::Notice { text: format!("预览：将{}「{keyword}」第 {rank} 名到期提醒（未保存）", if enabled { "订阅" } else { "取消" }) };
        }
        if let Err(e) = set_keyword_rank_reminder(env.ctx.storage(), env.uid, &keyword, rank, enabled).await {
            return ActionOutcome::Notice { text: format!("操作失败：{e}") };
        }
        if enabled {
            let inventory_key = keyword_rank_inventory_key(&keyword, rank);
            if let Ok(orders) = env.ctx.storage().list_ad_orders_for_keyword(AD_KIND_KEYWORD_RANK, &keyword, 500).await {
                if let Some(order) = orders.into_iter().find(|o| {
                    o.rank_position == Some(rank) && o.status == AD_ORDER_ACTIVE && o.ends_at.is_some()
                }) {
                    if let Some(expires_at) = order.ends_at {
                        crate::jobs::enqueue_keyword_rank_reminder(&*env.ctx, env.uid, &keyword, rank, &inventory_key, order.id, expires_at).await;
                    }
                }
            }
        }
        ActionOutcome::Page({
            let (slot, board, tokens) = keyword_rank_page_inputs(env, &keyword).await;
            crate::result_views::ads::keyword_rank_reminder_view(&keyword, slot.as_ref(), board, &tokens, rank, enabled)
        })
    })
}

pub(super) fn keyword_buy<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Notice { text: "订单参数无效。".into() }; };
        let Some(order) = env.ctx.storage().get_ad_order(order_id).await.ok().flatten() else {
            return ActionOutcome::Notice { text: "订单不存在或无权查看。".into() };
        };
        if order.owner_tg_uid != env.uid || order.kind != AD_KIND_KEYWORD_RANK {
            return ActionOutcome::Notice { text: "关键词订单不存在或无权查看。".into() };
        }
        pay_ad_order_outcome(env, order_id).await
    })
}
