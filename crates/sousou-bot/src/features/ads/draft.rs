//! 广告下单/编辑多步会话状态：草稿、问题、步骤推进与确认页。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sousou_core::ids::ActionId;
use sousou_core::view::{ButtonSpec, PageView};
use sousou_core::*;

use crate::actions::{ActionEnv, ActionPrompt};

use super::actions::{ORDER_CREATE_ID, ORDER_EDIT_ID};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct ActionAdFlowState {
    pub(super) slot_id: i64,
    pub(super) request_key: String,
    pub(super) step: String,
    pub(super) title: String,
    pub(super) target_url: String,
    pub(super) keyword: String,
    pub(super) match_mode: String,
    pub(super) target_chat: String,
    pub(super) content: String,
    pub(super) edit_order_id: Option<i64>,
}

const ACTION_AD_DRAFT_PREFIX: &str = "action_ad_order_draft:";
const LEGACY_AD_DRAFT_PREFIX: &str = "ad_order_draft:";

pub(super) async fn save_action_draft(env: &ActionEnv<'_>, uid: i64, state: &ActionAdFlowState) {
    if env.preview() { return; }
    if let Ok(value) = serde_json::to_value(state) {
        let _ = env.ctx.storage().put_setting(&format!("{ACTION_AD_DRAFT_PREFIX}{uid}"), &value).await;
    }
}

pub(super) async fn load_action_draft(env: &ActionEnv<'_>, uid: i64) -> Option<ActionAdFlowState> {
    for prefix in [ACTION_AD_DRAFT_PREFIX, LEGACY_AD_DRAFT_PREFIX] {
        if let Some(value) = env.ctx.storage().get_setting(&format!("{prefix}{uid}")).await.ok().flatten() {
            if !value.is_null() {
                if let Ok(state) = serde_json::from_value::<ActionAdFlowState>(value) {
                    return Some(state);
                }
            }
        }
    }
    None
}

pub(super) async fn clear_action_draft(env: &ActionEnv<'_>, uid: i64) {
    let _ = env.ctx.storage().put_setting(&format!("{ACTION_AD_DRAFT_PREFIX}{uid}"), &Value::Null).await;
    let _ = env.ctx.storage().put_setting(&format!("{LEGACY_AD_DRAFT_PREFIX}{uid}"), &serde_json::json!({})).await;
}

/// 统一广告订单确认页：由 action 层查好订单与营销余额后交给 `result_views::ads::ad_order_view`
/// 纯呈现（视图层不再读 storage，见 docs/backend-layering-contract.md §4.7）。
pub(super) async fn render_ad_order_page(env: &ActionEnv<'_>, order_id: i64) -> Option<PageView> {
    let order = env.ctx.storage().get_ad_order(order_id).await.ok().flatten()?;
    if order.owner_tg_uid != env.uid {
        return None;
    }
    let wallet = env.ctx.storage().get_wallet(env.uid).await.unwrap_or_default();
    crate::result_views::ads::ad_order_view(order, wallet.ad_balance_cents)
}

pub(super) fn state_from_session(session: &sousou_core::action::PendingActionSession) -> Option<ActionAdFlowState> {
    session.partial_inputs.get("state").and_then(|v| serde_json::from_value(v.clone()).ok())
}

pub(super) fn store_state_in_session(session: &mut sousou_core::action::PendingActionSession, state: &ActionAdFlowState) {
    if let Ok(value) = serde_json::to_value(state) {
        session.partial_inputs.insert("state".into(), value);
    }
    session.step = state.step.clone();
}

pub(super) fn prompt_for_state(state: &ActionAdFlowState, text: String) -> ActionPrompt {
    let session = sousou_core::action::PendingActionSession {
        action_id: ActionId::new(if state.edit_order_id.is_some() { ORDER_EDIT_ID } else { ORDER_CREATE_ID }),
        step: state.step.clone(),
        partial_inputs: BTreeMap::from([("state".to_string(), serde_json::to_value(state).unwrap_or(Value::Null))]),
        prompt_message_id: 0,
        expires_at_unix_ms: 0,
    };
    ActionPrompt { text, session, cancel_label: Some("取消".into()) }
}

pub(super) fn prompt_for_session(session: &sousou_core::action::PendingActionSession, text: String) -> ActionPrompt {
    ActionPrompt { text, session: session.clone(), cancel_label: Some("取消".into()) }
}

pub(super) fn ad_step_question(state: &ActionAdFlowState, slot: &AdSlot) -> String {
    match state.step.as_str() {
        "title" => "📝 <b>广告下单 · 标题</b>\n\n请输入广告标题（1–80 字）：".into(),
        "url" => "🔗 <b>广告下单 · 链接</b>\n\n请输入跳转链接（以 http:// 或 https:// 开头，不超过 500 字）：".into(),
        "keyword" => {
            if ad_kind_requires_keyword(&slot.kind) {
                format!("🔑 <b>广告下单 · 关键词</b>\n\n请输入「{}」的触发关键词/品牌词：", crate::view_support::html_escape(ad_kind_label(&slot.kind)))
            } else {
                "🔑 <b>广告下单 · 关键词（可选）</b>\n\n请输入触发关键词；发送 <code>-</code> 表示全站投放：".into()
            }
        }
        "match_mode" => "🎯 <b>广告下单 · 匹配方式</b>\n\n发送 <code>1</code> 使用模糊匹配，<code>2</code> 使用精确匹配：".into(),
        "target_chat" => "📌 <b>广告下单 · 投放目标</b>\n\n请输入目标群/频道的数字 ID 或 @用户名：".into(),
        "content" => "✍️ <b>广告下单 · 文案（可选）</b>\n\n请输入广告文案；发送 <code>-</code> 跳过：".into(),
        "confirm" => "🧾 <b>请确认广告订单</b>".into(),
        _ => "🧾 <b>请确认广告订单</b>".into(),
    }
}

pub(super) fn step_before_external(slot: &AdSlot) -> &'static str {
    if ad_kind_is_external(&slot.kind) {
        if slot.target_chat.trim().is_empty() { "target_chat" } else { "content" }
    } else { "confirm" }
}

pub(super) fn step_after_keyword(slot: &AdSlot, keyword: &str) -> &'static str {
    if !keyword.trim().is_empty() && ad_kind_uses_keyword(&slot.kind) { "match_mode" }
    else { step_before_external(slot) }
}

pub(super) async fn confirm_page_for_create(env: &ActionEnv<'_>, state: &ActionAdFlowState, slot: &AdSlot) -> PageView {
    let wallet = env.ctx.storage().get_wallet(env.uid).await.unwrap_or_default();
    let mut text = format!(
        "🧾 <b>请确认广告订单</b>\n\n广告位：{}\n类型：{}\n标题：{}\n链接：{}\n时长：{} 天\n应付金额：<code>{} USDT</code>\n当前营销余额：<code>{} USDT</code>",
        crate::view_support::html_escape(&slot.name),
        crate::view_support::html_escape(ad_kind_label(&slot.kind)),
        crate::view_support::html_escape(&state.title),
        crate::view_support::html_escape(&state.target_url),
        slot.duration_days,
        crate::view_support::fmt_usdt2(slot.price_cents),
        crate::view_support::fmt_usdt2(wallet.ad_balance_cents),
    );
    if !state.keyword.trim().is_empty() {
        text.push_str(&format!("\n关键词：{}（{}）", crate::view_support::html_escape(&state.keyword), if state.match_mode == "exact" { "精确匹配" } else { "模糊匹配" }));
    }
    if ad_kind_is_external(&slot.kind) {
        let target = if state.target_chat.trim().is_empty() { slot.target_chat.trim() } else { state.target_chat.trim() };
        text.push_str(&format!("\n投放目标：{}", crate::view_support::html_escape(target)));
    }
    if !state.content.trim().is_empty() {
        text.push_str(&format!("\n广告文案：{}", crate::view_support::html_escape(&state.content)));
    }
    PageView::new("确认广告订单", text).with_rows(vec![vec![
        ButtonSpec::action("📝 提交订单", ORDER_CREATE_ID, &["confirm=true"]),
        ButtonSpec::action("取消", ORDER_CREATE_ID, &["cancel=true"]),
    ]])
}

pub(super) fn confirm_page_for_edit(state: &ActionAdFlowState) -> PageView {
    let order_id = state.edit_order_id.unwrap_or(0);
    let text = format!(
        "✏️ <b>确认修改广告创意</b>\n\n订单编号：<code>#{}</code>\n标题：{}\n链接：{}\n\n保存后立即回到订单页，不会重新扣款。",
        order_id,
        crate::view_support::html_escape(&state.title),
        crate::view_support::html_escape(&state.target_url),
    );
    PageView::new("确认修改创意", text).with_rows(vec![vec![
        ButtonSpec::callback("📝 保存修改", format!("a:{ORDER_EDIT_ID}:order_id={order_id}:confirm=true")),
        ButtonSpec::action("取消", ORDER_CREATE_ID, &["cancel=true"]),
    ]])
}
