//! Atomic ad actions. Handlers own validation and data access; Telegram
//! delivery and session storage remain in `handlers/action_runtime.rs`.

use std::collections::BTreeMap;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract,
    ActionOutputField, ActionOutputKind, InputSource, SelectOption, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::view::{ButtonSpec, PageView};
use sousou_core::*;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionPrompt, ActionRegistry};

pub const SLOTS_QUERY_ID: &str = "ads.slots.query";
pub const ORDER_CREATE_ID: &str = "ads.order.create";
pub const ORDER_EDIT_ID: &str = "ads.order.edit_creative";
pub const ORDER_VIEW_ID: &str = "ads.order.view";
pub const ORDER_PAY_ID: &str = "ads.order.pay";
pub const ORDER_RECHARGE_ID: &str = "ads.order.recharge";
pub const KEYWORD_HOT_QUERY_ID: &str = "ads.keyword.hot.query";
pub const KEYWORD_EXPIRING_QUERY_ID: &str = "ads.keyword.expiring.query";
pub const KEYWORD_VIEW_ID: &str = "ads.keyword.view";
pub const KEYWORD_QUOTE_ID: &str = "ads.keyword.quote";
pub const KEYWORD_BUY_ID: &str = "ads.keyword.buy";
pub const KEYWORD_REMINDER_SET_ID: &str = "ads.keyword.reminder.set";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(slots_query_def(), slots_query);
    registry.register_with_input(order_create_def(), order_create, Some(order_create_input));
    registry.register_with_input(order_edit_def(), order_edit, Some(order_edit_input));
    registry.register(order_view_def(), order_view);
    registry.register(order_pay_def(), order_pay);
    registry.register(order_recharge_def(), order_recharge);
    registry.register(keyword_hot_query_def(), keyword_hot_query);
    registry.register(keyword_expiring_query_def(), keyword_expiring_query);
    registry.register(keyword_view_def(), keyword_view);
    registry.register(keyword_quote_def(), keyword_quote);
    registry.register(keyword_buy_def(), keyword_buy);
    registry.register(keyword_reminder_set_def(), keyword_reminder_set);
}

fn number_input(key: &str, label: &str, required: bool, sources: &[InputSource]) -> ActionInputField {
    ActionInputField {
        key: key.into(), label: label.into(), kind: ValueKind::Number, required,
        allowed_sources: sources.to_vec(),
    }
}

fn text_input(key: &str, label: &str, required: bool, sources: &[InputSource]) -> ActionInputField {
    ActionInputField {
        key: key.into(), label: label.into(), kind: ValueKind::Text, required,
        allowed_sources: sources.to_vec(),
    }
}

fn order_create_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ORDER_CREATE_ID),
        title: "创建广告订单".into(),
        description: String::new(),
        input: ActionInputSchema {
            fields: vec![
                number_input("slot_id", "广告位 ID", true, &[InputSource::CurrentItem, InputSource::Literal]),
                text_input("title", "标题", false, &[InputSource::UserInput]),
                text_input("url", "链接", false, &[InputSource::UserInput]),
                text_input("keyword", "关键词", false, &[InputSource::UserInput]),
                ActionInputField {
                    key: "match_mode".into(), label: "匹配方式".into(),
                    kind: ValueKind::Select { options: vec![
                        SelectOption { value: "broad".into(), label: "模糊匹配".into() },
                        SelectOption { value: "exact".into(), label: "精确匹配".into() },
                    ] },
                    required: false,
                    allowed_sources: vec![InputSource::UserInput],
                },
                text_input("target_chat", "投放目标", false, &[InputSource::UserInput]),
                text_input("content", "广告文案", false, &[InputSource::UserInput]),
                ActionInputField { key: "confirm".into(), label: "确认提交".into(), kind: ValueKind::Bool, required: false, allowed_sources: vec![InputSource::Literal] },
                ActionInputField { key: "cancel".into(), label: "取消下单".into(), kind: ValueKind::Bool, required: false, allowed_sources: vec![InputSource::Literal] },
            ],
        },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Template,
    }
}

fn order_edit_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ORDER_EDIT_ID),
        title: "修改广告创意".into(),
        description: String::new(),
        input: ActionInputSchema {
            fields: vec![
                number_input("order_id", "订单 ID", true, &[InputSource::CurrentItem, InputSource::Literal]),
                text_input("title", "标题", false, &[InputSource::UserInput]),
                text_input("url", "链接", false, &[InputSource::UserInput]),
                ActionInputField { key: "confirm".into(), label: "确认保存".into(), kind: ValueKind::Bool, required: false, allowed_sources: vec![InputSource::Literal] },
                ActionInputField { key: "cancel".into(), label: "取消编辑".into(), kind: ValueKind::Bool, required: false, allowed_sources: vec![InputSource::Literal] },
            ],
        },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Internal,
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ActionAdFlowState {
    slot_id: i64,
    request_key: String,
    step: String,
    title: String,
    target_url: String,
    keyword: String,
    match_mode: String,
    target_chat: String,
    content: String,
    edit_order_id: Option<i64>,
}

const ACTION_AD_DRAFT_PREFIX: &str = "action_ad_order_draft:";
const LEGACY_AD_DRAFT_PREFIX: &str = "ad_order_draft:";

async fn save_action_draft(env: &ActionEnv<'_>, uid: i64, state: &ActionAdFlowState) {
    if env.preview() { return; }
    if let Ok(value) = serde_json::to_value(state) {
        let _ = env.ctx.engine().storage.put_setting(&format!("{ACTION_AD_DRAFT_PREFIX}{uid}"), &value).await;
    }
}

async fn load_action_draft(env: &ActionEnv<'_>, uid: i64) -> Option<ActionAdFlowState> {
    for prefix in [ACTION_AD_DRAFT_PREFIX, LEGACY_AD_DRAFT_PREFIX] {
        if let Some(value) = env.ctx.engine().storage.get_setting(&format!("{prefix}{uid}")).await.ok().flatten() {
            if !value.is_null() {
                if let Ok(state) = serde_json::from_value::<ActionAdFlowState>(value) {
                    return Some(state);
                }
            }
        }
    }
    None
}

async fn clear_action_draft(env: &ActionEnv<'_>, uid: i64) {
    let _ = env.ctx.engine().storage.put_setting(&format!("{ACTION_AD_DRAFT_PREFIX}{uid}"), &Value::Null).await;
    let _ = env.ctx.engine().storage.put_setting(&format!("{LEGACY_AD_DRAFT_PREFIX}{uid}"), &serde_json::json!({})).await;
}

/// 统一广告订单确认页：由 action 层查好订单与营销余额后交给 `result_views::ads::ad_order_view`
/// 纯呈现（视图层不再读 storage，见 docs/backend-layering-contract.md §4.7）。
async fn render_ad_order_page(env: &ActionEnv<'_>, order_id: i64) -> Option<PageView> {
    let order = env.ctx.engine().storage.get_ad_order(order_id).await.ok().flatten()?;
    if order.owner_tg_uid != env.uid {
        return None;
    }
    let wallet = env.ctx.engine().storage.get_wallet(env.uid).await.unwrap_or_default();
    crate::result_views::ads::ad_order_view(order, wallet.ad_balance_cents)
}

fn state_from_session(session: &sousou_core::action::PendingActionSession) -> Option<ActionAdFlowState> {
    session.partial_inputs.get("state").and_then(|v| serde_json::from_value(v.clone()).ok())
}

fn store_state_in_session(session: &mut sousou_core::action::PendingActionSession, state: &ActionAdFlowState) {
    if let Ok(value) = serde_json::to_value(state) {
        session.partial_inputs.insert("state".into(), value);
    }
    session.step = state.step.clone();
}

fn prompt_for_state(state: &ActionAdFlowState, text: String) -> ActionPrompt {
    let session = sousou_core::action::PendingActionSession {
        action_id: ActionId::new(if state.edit_order_id.is_some() { ORDER_EDIT_ID } else { ORDER_CREATE_ID }),
        step: state.step.clone(),
        partial_inputs: BTreeMap::from([("state".to_string(), serde_json::to_value(state).unwrap_or(Value::Null))]),
        prompt_message_id: 0,
        expires_at_unix_ms: 0,
    };
    ActionPrompt { text, session, cancel_label: Some("取消".into()) }
}

fn prompt_for_session(session: &sousou_core::action::PendingActionSession, text: String) -> ActionPrompt {
    ActionPrompt { text, session: session.clone(), cancel_label: Some("取消".into()) }
}

fn ad_step_question(state: &ActionAdFlowState, slot: &AdSlot) -> String {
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

fn step_before_external(slot: &AdSlot) -> &'static str {
    if ad_kind_is_external(&slot.kind) {
        if slot.target_chat.trim().is_empty() { "target_chat" } else { "content" }
    } else { "confirm" }
}

fn step_after_keyword(slot: &AdSlot, keyword: &str) -> &'static str {
    if !keyword.trim().is_empty() && ad_kind_uses_keyword(&slot.kind) { "match_mode" }
    else { step_before_external(slot) }
}

async fn confirm_page_for_create(env: &ActionEnv<'_>, state: &ActionAdFlowState, slot: &AdSlot) -> PageView {
    let wallet = env.ctx.engine().storage.get_wallet(env.uid).await.unwrap_or_default();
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

fn confirm_page_for_edit(state: &ActionAdFlowState) -> PageView {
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

fn slots_query_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(SLOTS_QUERY_ID), title: "查询广告位".into(), description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![
                ActionOutputField { key: "slot_id".into(), label: "广告位 ID".into(), kind: ValueKind::Number },
                ActionOutputField { key: "title".into(), label: "广告位".into(), kind: ValueKind::Text },
            ],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

fn order_view_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ORDER_VIEW_ID), title: "查看广告订单".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![number_input("order_id", "订单 ID", true, &[InputSource::CurrentItem, InputSource::Literal])] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn order_pay_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ORDER_PAY_ID), title: "支付广告订单".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![number_input("order_id", "订单 ID", true, &[InputSource::CurrentItem, InputSource::Literal])] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Payment,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn order_recharge_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ORDER_RECHARGE_ID), title: "广告订单充值".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![number_input("order_id", "订单 ID", true, &[InputSource::CurrentItem, InputSource::Literal])] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn keyword_hot_query_def() -> ActionDef {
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

fn keyword_expiring_query_def() -> ActionDef {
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

fn keyword_view_def() -> ActionDef {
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

fn keyword_quote_def() -> ActionDef {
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

fn keyword_buy_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(KEYWORD_BUY_ID), title: "购买关键词广告".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![number_input("order_id", "订单 ID", true, &[InputSource::CurrentItem, InputSource::Literal])] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Payment,
        binding_mode: ActionBindingMode::Internal,
    }
}

fn keyword_reminder_set_def() -> ActionDef {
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

fn order_create<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        if input.bool("cancel") == Some(true) {
            clear_action_draft(env, env.uid).await;
            return ActionOutcome::EditText("已取消广告下单。".into());
        }
        if input.bool("confirm") == Some(true) {
            if env.preview() {
                return ActionOutcome::Toast { text: "预览：将提交广告订单（未写入）。".into() };
            }
            let Some(state) = load_action_draft(env, env.uid).await else {
                return ActionOutcome::Toast { text: "下单会话已失效，请返回广告中心重新选择。".into() };
            };
            let Some(slot) = env.ctx.engine().storage.get_ad_slot(state.slot_id).await.ok().flatten() else {
                clear_action_draft(env, env.uid).await;
                return ActionOutcome::Toast { text: "广告位不存在或已下线。".into() };
            };
            if let Some(order_id) = state.edit_order_id {
                return match env.ctx.engine().storage.update_ad_order_creative(order_id, env.uid, &state.title, &state.target_url, &state.content).await {
                    Ok(Some(_)) => match render_ad_order_page(env, order_id).await {
                        Some(page) => { clear_action_draft(env, env.uid).await; ActionOutcome::Page(page) }
                        None => ActionOutcome::Toast { text: "创意已保存，但订单页暂时无法显示。".into() },
                    },
                    Ok(None) => ActionOutcome::Toast { text: "订单不存在或无权查看。".into() },
                    Err(e) => ActionOutcome::Toast { text: format!("保存失败：{e}") },
                };
            }
            let draft = AdOrderDraft {
                slot_id: slot.id,
                request_key: state.request_key.clone(),
                title: state.title.clone(),
                target_url: state.target_url.clone(),
                keyword: state.keyword.clone(),
                content: state.content.clone(),
                match_mode: state.match_mode.clone(),
                is_nsfw: false,
                target_chat: state.target_chat.clone(),
                rank_position: None,
                ..Default::default()
            };
            return match env.ctx.engine().storage.create_ad_order(env.uid, &draft).await {
                Ok(order) => {
                    clear_action_draft(env, env.uid).await;
                    match render_ad_order_page(env, order.id).await {
                        Some(page) => ActionOutcome::Page(page),
                        None => ActionOutcome::Toast { text: "订单已创建，但订单页暂时无法显示，请返回广告中心查看。".into() },
                    }
                }
                Err(e) => {
                    clear_action_draft(env, env.uid).await;
                    ActionOutcome::Toast { text: format!("下单失败：{e}") }
                }
            };
        }
        let Some(slot_id) = input.i64("slot_id") else {
            return ActionOutcome::Toast { text: "广告位参数无效。".into() };
        };
        let Some(slot) = env.ctx.engine().storage.get_ad_slot(slot_id).await.ok().flatten() else {
            return ActionOutcome::Toast { text: "广告位不存在或已下线。".into() };
        };
        if !slot.enabled {
            return ActionOutcome::Toast { text: "该广告位暂未开放购买。".into() };
        }
        let state = ActionAdFlowState {
            slot_id: slot.id,
            request_key: format!("{}-{}", env.uid, Utc::now().timestamp_millis()),
            step: "title".into(),
            match_mode: "broad".into(),
            ..Default::default()
        };
        let text = ad_step_question(&state, &slot);
        ActionOutcome::Prompt(prompt_for_state(&state, format!("{text}\n\n发送 /cancel 取消。")))
    })
}

fn order_create_input<'a>(
    env: &'a ActionEnv<'a>,
    session: &'a mut sousou_core::action::PendingActionSession,
    text: &'a str,
) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(mut state) = state_from_session(session) else {
            return ActionOutcome::Toast { text: "下单会话已失效，请返回广告中心重新选择。".into() };
        };
        let Some(slot) = env.ctx.engine().storage.get_ad_slot(state.slot_id).await.ok().flatten() else {
            clear_action_draft(env, env.uid).await;
            return ActionOutcome::Toast { text: "广告位不存在或已下线。".into() };
        };
        let input = text.trim();
        let error: Option<&'static str> = match state.step.as_str() {
            "title" => {
                if input.is_empty() || input.chars().count() > 80 { Some("广告标题需为 1–80 字。") }
                else { state.title = input.into(); state.step = "url".into(); None }
            }
            "url" => {
                if input.is_empty() || input.chars().count() > 500 || !(input.starts_with("https://") || input.starts_with("http://")) {
                    Some("链接需以 http:// 或 https:// 开头，且不超过 500 字。")
                } else {
                    state.target_url = input.into();
                    state.step = if state.edit_order_id.is_some() { "confirm".into() } else if ad_kind_uses_keyword(&slot.kind) { "keyword".into() } else { step_before_external(&slot).into() };
                    None
                }
            }
            "keyword" => {
                let keyword = if input == "-" { "" } else { input };
                if ad_kind_requires_keyword(&slot.kind) && keyword.is_empty() { Some("该广告位必须填写关键词/品牌词。") }
                else if keyword.chars().count() > 80 { Some("关键词不超过 80 字。") }
                else { state.keyword = keyword.into(); state.step = step_after_keyword(&slot, keyword).into(); None }
            }
            "match_mode" => {
                let mode = match input.to_ascii_lowercase().as_str() { "1" | "模糊" | "broad" | "b" => Some("broad"), "2" | "精确" | "exact" | "e" => Some("exact"), _ => None };
                if let Some(mode) = mode { state.match_mode = mode.into(); state.step = step_before_external(&slot).into(); None }
                else { Some("请发送 1（模糊匹配）或 2（精确匹配）。") }
            }
            "target_chat" => {
                if !ad_target_chat_valid(input) { Some("目标须为数字群 ID 或 @频道/群组用户名。") }
                else { state.target_chat = input.into(); state.step = "content".into(); None }
            }
            "content" => {
                let content = if input == "-" { "" } else { input };
                if content.chars().count() > 1000 { Some("广告文案不超过 1000 字。") }
                else { state.content = content.into(); state.step = "confirm".into(); None }
            }
            _ => { state.step = "confirm".into(); None }
        };
        if let Some(error) = error {
            store_state_in_session(session, &state);
            return ActionOutcome::Prompt(prompt_for_session(session, format!("⚠️ {error}\n\n{}", ad_step_question(&state, &slot))));
        }
        if state.step == "confirm" {
            save_action_draft(env, env.uid, &state).await;
            return ActionOutcome::Page(if state.edit_order_id.is_some() { confirm_page_for_edit(&state) } else { confirm_page_for_create(env, &state, &slot).await });
        }
        store_state_in_session(session, &state);
        ActionOutcome::Prompt(prompt_for_session(session, ad_step_question(&state, &slot)))
    })
}

fn order_edit<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        if input.bool("cancel") == Some(true) {
            clear_action_draft(env, env.uid).await;
            return ActionOutcome::EditText("已取消广告创意修改。".into());
        }
        let Some(order_id) = input.i64("order_id") else {
            return ActionOutcome::Toast { text: "订单参数无效。".into() };
        };
        if input.bool("confirm") == Some(true) {
            if env.preview() {
                return ActionOutcome::Toast { text: "预览：将保存广告创意修改（未写入）。".into() };
            }
            let Some(state) = load_action_draft(env, env.uid).await else {
                return ActionOutcome::Toast { text: "编辑会话已失效，请重新打开订单。".into() };
            };
            if state.edit_order_id != Some(order_id) {
                return ActionOutcome::Toast { text: "编辑会话与订单不匹配，请重新打开订单。".into() };
            }
            return match env.ctx.engine().storage.update_ad_order_creative(order_id, env.uid, &state.title, &state.target_url, &state.content).await {
                Ok(Some(_)) => {
                    clear_action_draft(env, env.uid).await;
                    match render_ad_order_page(env, order_id).await {
                        Some(page) => ActionOutcome::Page(page),
                        None => ActionOutcome::Toast { text: "创意已保存，但订单页暂时无法显示。".into() },
                    }
                }
                Ok(None) => ActionOutcome::Toast { text: "订单不存在或无权查看。".into() },
                Err(e) => ActionOutcome::Toast { text: format!("保存失败：{e}") },
            };
        }
        let Some(order) = env.ctx.engine().storage.get_ad_order(order_id).await.ok().flatten().filter(|o| o.owner_tg_uid == env.uid) else {
            return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() };
        };
        if !matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
            return ActionOutcome::Toast { text: "订单已进入投放或终结，不能修改创意。".into() };
        }
        let Some(slot) = env.ctx.engine().storage.get_ad_slot(order.slot_id).await.ok().flatten() else {
            return ActionOutcome::Toast { text: "广告位不存在或已下线。".into() };
        };
        if env.preview() {
            return ActionOutcome::Toast { text: "预览：将编辑广告创意（未修改）。".into() };
        }
        let state = ActionAdFlowState {
            slot_id: order.slot_id,
            request_key: format!("edit:{}", order.id),
            step: "title".into(),
            title: order.title,
            target_url: order.target_url,
            keyword: order.keyword,
            match_mode: order.match_mode,
            target_chat: order.target_chat,
            content: order.content,
            edit_order_id: Some(order.id),
        };
        let text = format!("✏️ <b>修改广告创意 · 标题</b>\n\n当前标题：{}\n请输入新的广告标题（1–80 字）：", crate::view_support::html_escape(&state.title));
        let _ = slot;
        ActionOutcome::Prompt(prompt_for_state(&state, format!("{text}\n\n发送 /cancel 取消。")))
    })
}

fn order_edit_input<'a>(
    env: &'a ActionEnv<'a>,
    session: &'a mut sousou_core::action::PendingActionSession,
    text: &'a str,
) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(mut state) = state_from_session(session) else {
            return ActionOutcome::Toast { text: "编辑会话已失效，请重新打开订单。".into() };
        };
        let Some(slot) = env.ctx.engine().storage.get_ad_slot(state.slot_id).await.ok().flatten() else {
            return ActionOutcome::Toast { text: "广告位不存在或已下线。".into() };
        };
        let input = text.trim();
        let error: Option<&'static str> = match state.step.as_str() {
            "title" => {
                if input.is_empty() || input.chars().count() > 80 { Some("广告标题需为 1–80 字。") }
                else { state.title = input.into(); state.step = "url".into(); None }
            }
            "url" => {
                if input.is_empty() || input.chars().count() > 500 || !(input.starts_with("https://") || input.starts_with("http://")) {
                    Some("链接需以 http:// 或 https:// 开头，且不超过 500 字。")
                } else { state.target_url = input.into(); state.step = "confirm".into(); None }
            }
            _ => { state.step = "confirm".into(); None }
        };
        if let Some(error) = error {
            store_state_in_session(session, &state);
            return ActionOutcome::Prompt(prompt_for_session(session, format!("⚠️ {error}\n\n{}", ad_step_question(&state, &slot))));
        }
        if state.step == "confirm" {
            save_action_draft(env, env.uid, &state).await;
            return ActionOutcome::Page(confirm_page_for_edit(&state));
        }
        store_state_in_session(session, &state);
        let question = if state.step == "url" {
            format!("🔗 <b>修改广告创意 · 链接</b>\n\n当前链接：{}\n请输入新的跳转链接（以 http:// 或 https:// 开头）：", crate::view_support::html_escape(&state.target_url))
        } else {
            ad_step_question(&state, &slot)
        };
        ActionOutcome::Prompt(prompt_for_session(session, question))
    })
}

fn slots_query<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let slots = env.ctx.engine().storage.list_ad_slots(false).await.unwrap_or_default();
        let rows = slots.into_iter().map(|slot| {
            BTreeMap::from([
                ("slot_id".to_string(), Value::from(slot.id)),
                ("title".to_string(), Value::from(slot.name)),
            ])
        }).collect();
        ActionOutcome::Data { rows, next_inputs: None }
    })
}

fn keyword_hot_query<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let data = crate::queries::hot_keywords(env.ctx.engine().as_ref(), HotWindow::SevenDays, 10).await;
        let rows = data.keywords.into_iter().map(|item| {
            BTreeMap::from([("keyword".to_string(), Value::from(item.keyword))])
        }).collect();
        ActionOutcome::Data { rows, next_inputs: None }
    })
}

fn keyword_expiring_query<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let orders = expiring_keyword_rank_orders(env.ctx.engine().storage.as_ref(), Utc::now(), 7).await.unwrap_or_default();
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

fn order_view<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Toast { text: "订单参数无效。".into() }; };
        match render_ad_order_page(env, order_id).await {
            Some(page) => ActionOutcome::Page(page),
            None => ActionOutcome::Toast { text: "订单不存在或无权查看。".into() },
        }
    })
}

fn order_recharge<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Toast { text: "订单参数无效。".into() }; };
        let owned = env.ctx.engine().storage.get_ad_order(order_id).await.ok().flatten()
            .is_some_and(|order| order.owner_tg_uid == env.uid);
        if !owned { return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() }; }
        ActionOutcome::Page(crate::result_views::ads::ad_order_recharge_view(order_id))
    })
}

async fn pay_ad_order_outcome(env: &ActionEnv<'_>, order_id: i64) -> ActionOutcome {
    let Some(order) = env.ctx.engine().storage.get_ad_order(order_id).await.ok().flatten() else {
        return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() };
    };
    if order.owner_tg_uid != env.uid {
        return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() };
    }
    if env.preview() {
        return ActionOutcome::Toast { text: format!("预览：将支付广告订单 #{order_id}（未扣款）") };
    }
    match env.ctx.engine().storage.pay_ad_order(order_id, env.uid).await {
        Ok(_) => match render_ad_order_page(env, order_id).await {
            Some(page) => ActionOutcome::Page(page),
            None => ActionOutcome::Toast { text: "支付成功，但订单页暂时无法显示。".into() },
        },
        Err(SousouError::InsufficientBalance { required, available }) => {
            let text = format!(
                "营销余额不足：需要 {} USDT，当前 {} USDT，请先充值。",
                crate::view_support::fmt_usdt2(required), crate::view_support::fmt_usdt2(available)
            );
            match render_ad_order_page(env, order_id).await {
                Some(page) => ActionOutcome::ToastThenPage { text, page },
                None => ActionOutcome::Toast { text },
            }
        }
        Err(e) => ActionOutcome::Toast { text: format!("支付失败：{e}") },
    }
}

fn order_pay<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Toast { text: "订单参数无效。".into() }; };
        pay_ad_order_outcome(env, order_id).await
    })
}

fn keyword_buy<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Toast { text: "订单参数无效。".into() }; };
        let Some(order) = env.ctx.engine().storage.get_ad_order(order_id).await.ok().flatten() else {
            return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() };
        };
        if order.owner_tg_uid != env.uid || order.kind != AD_KIND_KEYWORD_RANK {
            return ActionOutcome::Toast { text: "关键词订单不存在或无权查看。".into() };
        }
        pay_ad_order_outcome(env, order_id).await
    })
}

async fn keyword_from_input(env: &ActionEnv<'_>, input: &ActionInput) -> Option<String> {
    if let Some(keyword) = input.str("keyword").map(str::trim).filter(|s| !s.is_empty()) {
        return Some(keyword.to_string());
    }
    let token = input.str("keyword_token").map(str::trim).filter(|s| !s.is_empty())?;
    env.ctx.engine().storage.get_query_token(token).await.ok().flatten()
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
    let slot = primary_keyword_rank_slot(env.ctx.engine().storage.as_ref()).await.ok().flatten();
    let board = match &slot {
        Some(slot) if slot.enabled => {
            build_keyword_rank_board(env.ctx.engine().storage.as_ref(), slot, keyword, Some(env.uid), Utc::now())
                .await
                .map_err(|e| e.to_string())
        }
        Some(_) => Err(String::new()),
        None => Err(String::new()),
    };
    let tokens = match &board {
        Ok(board) => crate::result_views::ads::store_keyword_tokens(env.ctx.engine().storage.as_ref(), board).await,
        Err(_) => crate::result_views::ads::KeywordButtonTokens { keyword: None, related: Vec::new() },
    };
    (slot, board, tokens)
}

fn keyword_view<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(keyword) = keyword_from_input(env, &input).await else {
            return ActionOutcome::Toast { text: "请提供关键词。".into() };
        };
        let (slot, board, tokens) = keyword_rank_page_inputs(env, &keyword).await;
        ActionOutcome::Page(crate::result_views::ads::keyword_rank_result_view(&keyword, slot.as_ref(), board, &tokens))
    })
}

fn keyword_quote<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(keyword) = keyword_from_input(env, &input).await else {
            return ActionOutcome::Toast { text: "关键词不能为空。".into() };
        };
        let Some(rank) = input.i64("rank").and_then(|v| i32::try_from(v).ok()) else {
            return ActionOutcome::Toast { text: "名次参数无效。".into() };
        };
        if env.preview() {
            return ActionOutcome::Toast { text: format!("预览：将查询「{keyword}」第 {rank} 名报价（未创建订单）") };
        }
        let Some(slot) = primary_keyword_rank_slot(env.ctx.engine().storage.as_ref()).await.ok().flatten() else {
            return ActionOutcome::Toast { text: "关键词排名广告暂未配置。".into() };
        };
        match quote_keyword_rank_order(env.ctx.engine().storage.as_ref(), &slot, env.uid, &keyword, rank, Utc::now()).await {
            Ok(order) => {
                // 视图层不读 storage：由 action 层重新读回订单再交给纯呈现函数。
                let order = env.ctx.engine().storage.get_ad_order(order.id).await.ok().flatten()
                    .filter(|o| o.owner_tg_uid == env.uid && o.kind == AD_KIND_KEYWORD_RANK);
                match order {
                    Some(order) => ActionOutcome::Page(crate::result_views::ads::keyword_rank_quote_view(order)),
                    None => ActionOutcome::Toast { text: "订单不存在或无权查看。".into() },
                }
            }
            Err(e) => ActionOutcome::Toast { text: format!("无法报价：{e}") },
        }
    })
}

fn keyword_reminder_set<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(keyword) = keyword_from_input(env, &input).await else {
            return ActionOutcome::Toast { text: "关键词不能为空。".into() };
        };
        let Some(rank) = input.i64("rank").and_then(|v| i32::try_from(v).ok()) else {
            return ActionOutcome::Toast { text: "名次参数无效。".into() };
        };
        let Some(enabled) = input.bool("enabled") else {
            return ActionOutcome::Toast { text: "提醒开关参数无效。".into() };
        };
        if env.preview() {
            return ActionOutcome::Toast { text: format!("预览：将{}「{keyword}」第 {rank} 名到期提醒（未保存）", if enabled { "订阅" } else { "取消" }) };
        }
        if let Err(e) = set_keyword_rank_reminder(env.ctx.engine().storage.as_ref(), env.uid, &keyword, rank, enabled).await {
            return ActionOutcome::Toast { text: format!("操作失败：{e}") };
        }
        if enabled {
            let inventory_key = keyword_rank_inventory_key(&keyword, rank);
            if let Ok(orders) = env.ctx.engine().storage.list_ad_orders_for_keyword(AD_KIND_KEYWORD_RANK, &keyword, 500).await {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::test_support::{test_ctx, NoReward};

    fn env<'a>(ctx: &'a crate::handlers::BotRuntimeContext, reward: &'a dyn crate::actions::RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv { ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward, channel_ops: None }
    }

    #[tokio::test]
    async fn slots_and_keyword_queries_return_data() {
        let (ctx, storage) = test_ctx(false).await;
        let mut slot = storage.list_ad_slots(true).await.unwrap().into_iter().next().unwrap();
        slot.enabled = true;
        storage.upsert_ad_slot(&slot).await.unwrap();
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::actions::registry();
        let out = registry.execute(SLOTS_QUERY_ID, &environment, ActionInput::empty()).await;
        let ActionOutcome::Data { rows, .. } = out else { panic!("expected slots data, got {out:?}"); };
        assert!(!rows.is_empty());
        assert!(rows[0].get("slot_id").is_some() && rows[0].get("title").is_some());
        let out = registry.execute(KEYWORD_HOT_QUERY_ID, &environment, ActionInput::empty()).await;
        assert!(matches!(out, ActionOutcome::Data { .. }));
        let out = registry.execute(KEYWORD_VIEW_ID, &environment, ActionInput::empty().with("keyword", "测试")).await;
        assert!(matches!(out, ActionOutcome::Page(_)));
    }

    #[tokio::test]
    async fn order_pay_preview_has_no_wallet_side_effect() {
        let (ctx, storage) = test_ctx(true).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let mut seed = storage.list_ad_slots(true).await.unwrap().into_iter().find(|s| s.kind != AD_KIND_KEYWORD_RANK).unwrap();
        seed.enabled = true;
        let slot = storage.upsert_ad_slot(&seed).await.unwrap();
        let draft = AdOrderDraft {
            slot_id: slot.id,
            title: "测试广告".into(),
            target_url: "https://example.com".into(),
            keyword: "测试".into(),
            match_mode: "broad".into(),
            ..Default::default()
        };
        let order = storage.create_ad_order(42, &draft).await.unwrap();
        let before = storage.get_ad_order(order.id).await.unwrap().unwrap();
        let out = crate::actions::registry().execute(ORDER_PAY_ID, &environment, ActionInput::empty().with("order_id", order.id)).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
        let after = storage.get_ad_order(order.id).await.unwrap().unwrap();
        assert_eq!(before.status, after.status);
    }

    #[tokio::test]
    async fn keyword_quote_and_reminder_preview_are_side_effect_free() {
        let (ctx, storage) = test_ctx(true).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let out = crate::actions::registry().execute(KEYWORD_QUOTE_ID, &environment, ActionInput::empty().with("keyword", "测试").with("rank", 1_i64)).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
        assert!(storage.list_ad_orders(None, Some(42), 10).await.unwrap().is_empty());
        let out = crate::actions::registry().execute(KEYWORD_REMINDER_SET_ID, &environment, ActionInput::empty().with("keyword", "测试").with("rank", 1_i64).with("enabled", true)).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
    }
    async fn enabled_brand_slot(storage: &sousou_storage::MemoryStorage) -> AdSlot {
        let mut slot = storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_BRAND_CERT)
            .unwrap();
        slot.enabled = true;
        storage.upsert_ad_slot(&slot).await.unwrap()
    }

    #[tokio::test]
    async fn order_create_collects_fields_and_preview_confirm_does_not_write() {
        let (ctx, storage) = test_ctx(false).await;
        let slot = enabled_brand_slot(&storage).await;
        let reward = NoReward;
        let real_env = env(&ctx, &reward);
        let registry = crate::actions::registry();

        let out = registry
            .execute(ORDER_CREATE_ID, &real_env, ActionInput::empty().with("slot_id", slot.id))
            .await;
        let ActionOutcome::Prompt(prompt) = out else { panic!("expected prompt, got {out:?}"); };
        let mut session = prompt.session;
        for (text, expect_page) in [("测试广告", false), ("https://example.com", false), ("测试", false), ("1", true)] {
            let out = registry.handle_input(&real_env, &mut session, text).await;
            if expect_page {
                let ActionOutcome::Page(page) = out else { panic!("expected confirm page, got {out:?}"); };
                assert!(page.text().contains("请确认广告订单"));
            } else {
                let ActionOutcome::Prompt(next) = out else { panic!("expected prompt for {text}, got {out:?}"); };
                session = next.session;
            }
        }
        assert!(storage.list_ad_orders(None, Some(42), 10).await.unwrap().is_empty());

        let mut preview_ctx = ctx.clone();
        preview_ctx.preview = true;
        let preview_env = env(&preview_ctx, &reward);
        let out = registry
            .execute(ORDER_CREATE_ID, &preview_env, ActionInput::empty().with("confirm", true))
            .await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
        assert!(storage.list_ad_orders(None, Some(42), 10).await.unwrap().is_empty());

        let out = registry
            .execute(ORDER_CREATE_ID, &real_env, ActionInput::empty().with("confirm", true))
            .await;
        assert!(matches!(out, ActionOutcome::Page(_)), "{out:?}");
        let orders = storage.list_ad_orders(None, Some(42), 10).await.unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0].slot_id, slot.id);
        assert_eq!(orders[0].title, "测试广告");
    }

    #[tokio::test]
    async fn order_edit_collects_new_creative_and_saves_on_confirm() {
        let (ctx, storage) = test_ctx(false).await;
        let slot = enabled_brand_slot(&storage).await;
        let draft = AdOrderDraft {
            slot_id: slot.id,
            title: "旧标题".into(),
            target_url: "https://old.example".into(),
            keyword: "旧词".into(),
            match_mode: "broad".into(),
            ..Default::default()
        };
        let order = storage.create_ad_order(42, &draft).await.unwrap();
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::actions::registry();

        let out = registry
            .execute(ORDER_EDIT_ID, &environment, ActionInput::empty().with("order_id", order.id))
            .await;
        let ActionOutcome::Prompt(prompt) = out else { panic!("expected edit prompt, got {out:?}"); };
        let mut session = prompt.session;
        let out = registry.handle_input(&environment, &mut session, "新标题").await;
        let ActionOutcome::Prompt(next) = out else { panic!("expected url prompt, got {out:?}"); };
        session = next.session;
        let out = registry.handle_input(&environment, &mut session, "https://new.example").await;
        let ActionOutcome::Page(page) = out else { panic!("expected edit confirm page, got {out:?}"); };
        assert!(page.text().contains("确认修改广告创意"));
        let out = registry
            .execute(
                ORDER_EDIT_ID,
                &environment,
                ActionInput::empty().with("order_id", order.id).with("confirm", true),
            )
            .await;
        assert!(matches!(out, ActionOutcome::Page(_)), "{out:?}");
        let updated = storage.get_ad_order(order.id).await.unwrap().unwrap();
        assert_eq!(updated.title, "新标题");
        assert_eq!(updated.target_url, "https://new.example");
    }

}
