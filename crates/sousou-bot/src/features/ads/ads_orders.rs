//! 广告订单类动作：创建 / 创意修改 / 查看 / 支付 / 充值。

use chrono::Utc;
use sousou_core::action::{
    ActionBindingMode, ActionDef, ActionEffect, ActionInputField, ActionInputSchema,
    ActionOutputContract, ActionOutputKind, InputSource, SelectOption, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::*;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome};

use super::actions::{
    number_input, text_input, ORDER_CREATE_ID, ORDER_EDIT_ID, ORDER_PAY_ID, ORDER_RECHARGE_ID,
    ORDER_VIEW_ID,
};
use super::draft::{
    ad_step_question, clear_action_draft, confirm_page_for_create, confirm_page_for_edit,
    load_action_draft, prompt_for_session, prompt_for_state, render_ad_order_page, save_action_draft,
    state_from_session, step_after_keyword, step_before_external, store_state_in_session,
    ActionAdFlowState,
};

pub(super) fn order_create_def() -> ActionDef {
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

pub(super) fn order_edit_def() -> ActionDef {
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

pub(super) fn order_view_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ORDER_VIEW_ID), title: "查看广告订单".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![number_input("order_id", "订单 ID", true, &[InputSource::CurrentItem, InputSource::Literal])] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Internal,
    }
}

pub(super) fn order_pay_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ORDER_PAY_ID), title: "支付广告订单".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![number_input("order_id", "订单 ID", true, &[InputSource::CurrentItem, InputSource::Literal])] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Payment,
        binding_mode: ActionBindingMode::Internal,
    }
}

pub(super) fn order_recharge_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(ORDER_RECHARGE_ID), title: "广告订单充值".into(), description: String::new(),
        input: ActionInputSchema { fields: vec![number_input("order_id", "订单 ID", true, &[InputSource::CurrentItem, InputSource::Literal])] },
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Internal,
    }
}

pub(super) fn order_create<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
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
            let Some(slot) = env.ctx.storage().get_ad_slot(state.slot_id).await.ok().flatten() else {
                clear_action_draft(env, env.uid).await;
                return ActionOutcome::Toast { text: "广告位不存在或已下线。".into() };
            };
            if let Some(order_id) = state.edit_order_id {
                return match env.ctx.storage().update_ad_order_creative(order_id, env.uid, &state.title, &state.target_url, &state.content).await {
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
            return match env.ctx.storage().create_ad_order(env.uid, &draft).await {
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
        let Some(slot) = env.ctx.storage().get_ad_slot(slot_id).await.ok().flatten() else {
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

pub(super) fn order_create_input<'a>(
    env: &'a ActionEnv<'a>,
    session: &'a mut sousou_core::action::PendingActionSession,
    text: &'a str,
) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(mut state) = state_from_session(session) else {
            return ActionOutcome::Toast { text: "下单会话已失效，请返回广告中心重新选择。".into() };
        };
        let Some(slot) = env.ctx.storage().get_ad_slot(state.slot_id).await.ok().flatten() else {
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

pub(super) fn order_edit<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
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
            return match env.ctx.storage().update_ad_order_creative(order_id, env.uid, &state.title, &state.target_url, &state.content).await {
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
        let Some(order) = env.ctx.storage().get_ad_order(order_id).await.ok().flatten().filter(|o| o.owner_tg_uid == env.uid) else {
            return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() };
        };
        if !matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
            return ActionOutcome::Toast { text: "订单已进入投放或终结，不能修改创意。".into() };
        }
        let Some(slot) = env.ctx.storage().get_ad_slot(order.slot_id).await.ok().flatten() else {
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

pub(super) fn order_edit_input<'a>(
    env: &'a ActionEnv<'a>,
    session: &'a mut sousou_core::action::PendingActionSession,
    text: &'a str,
) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(mut state) = state_from_session(session) else {
            return ActionOutcome::Toast { text: "编辑会话已失效，请重新打开订单。".into() };
        };
        let Some(slot) = env.ctx.storage().get_ad_slot(state.slot_id).await.ok().flatten() else {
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

pub(super) fn order_view<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Toast { text: "订单参数无效。".into() }; };
        match render_ad_order_page(env, order_id).await {
            Some(page) => ActionOutcome::Page(page),
            None => ActionOutcome::Toast { text: "订单不存在或无权查看。".into() },
        }
    })
}

pub(super) fn order_recharge<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Toast { text: "订单参数无效。".into() }; };
        let owned = env.ctx.storage().get_ad_order(order_id).await.ok().flatten()
            .is_some_and(|order| order.owner_tg_uid == env.uid);
        if !owned { return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() }; }
        ActionOutcome::Page(crate::result_views::ads::ad_order_recharge_view(order_id))
    })
}

pub(super) async fn pay_ad_order_outcome(env: &ActionEnv<'_>, order_id: i64) -> ActionOutcome {
    let Some(order) = env.ctx.storage().get_ad_order(order_id).await.ok().flatten() else {
        return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() };
    };
    if order.owner_tg_uid != env.uid {
        return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() };
    }
    if env.preview() {
        return ActionOutcome::Toast { text: format!("预览：将支付广告订单 #{order_id}（未扣款）") };
    }
    match env.ctx.storage().pay_ad_order(order_id, env.uid).await {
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

pub(super) fn order_pay<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Toast { text: "订单参数无效。".into() }; };
        pay_ad_order_outcome(env, order_id).await
    })
}

fn keyword_buy<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Toast { text: "订单参数无效。".into() }; };
        let Some(order) = env.ctx.storage().get_ad_order(order_id).await.ok().flatten() else {
            return ActionOutcome::Toast { text: "订单不存在或无权查看。".into() };
        };
        if order.owner_tg_uid != env.uid || order.kind != AD_KIND_KEYWORD_RANK {
            return ActionOutcome::Toast { text: "关键词订单不存在或无权查看。".into() };
        }
        pay_ad_order_outcome(env, order_id).await
    })
}
