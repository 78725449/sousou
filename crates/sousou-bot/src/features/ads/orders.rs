//! 广告订单类动作：创建 / 创意修改 / 查看 / 支付 / 充值。

use chrono::Utc;
use sousou_core::action::{
    ActionBindingMode, ActionDef, ActionEffect, ActionInputField, ActionInputSchema,
    ActionOutputContract, ActionOutputKind, InputSource, SelectOption, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::*;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome};

use super::{
    number_input, text_input, ORDER_CREATE_ID, ORDER_EDIT_ID, ORDER_PAY_ID, ORDER_RECHARGE_ID,
    ORDER_VIEW_ID,
};
use super::draft::render_ad_order_page;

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

/// 创建广告订单：**输入全部由 flow 送来**（7 步 `Ask`/`Choose` → `Call`）。
///
/// 旧模型里这里是个状态机：返回 `ActionPrompt` 让动作自己一步步问（draft 存 DB）。
/// 新模型（§13）输入归 flow 的 step，`order_create` 只做「校验 + 落库」。
pub(super) fn order_create<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        if input.bool("cancel") == Some(true) {
            return ActionOutcome::ReplaceText("已取消广告下单。".into());
        }
        let Some(slot_id) = input.i64("slot_id") else {
            return ActionOutcome::Notice { text: "广告位参数无效。".into() };
        };
        let Some(slot) = env.ctx.storage().get_ad_slot(slot_id).await.ok().flatten() else {
            return ActionOutcome::Notice { text: "广告位不存在或已下线。".into() };
        };
        if !slot.enabled {
            return ActionOutcome::Notice { text: "该广告位暂未开放购买。".into() };
        }
        let title = input.str("title").unwrap_or("").trim().to_string();
        if title.is_empty() || title.chars().count() > 80 {
            return ActionOutcome::Notice { text: "广告标题需为 1–80 字。".into() };
        }
        let target_url = input.str("url").unwrap_or("").trim().to_string();
        if target_url.is_empty()
            || target_url.chars().count() > 500
            || !(target_url.starts_with("https://") || target_url.starts_with("http://"))
        {
            return ActionOutcome::Notice {
                text: "链接需以 http:// 或 https:// 开头，且不超过 500 字。".into(),
            };
        }
        let keyword = input.str("keyword").unwrap_or("").trim().to_string();
        if ad_kind_requires_keyword(&slot.kind) && keyword.is_empty() {
            return ActionOutcome::Notice { text: "该广告位必须填写关键词/品牌词。".into() };
        }
        if keyword.chars().count() > 80 {
            return ActionOutcome::Notice { text: "关键词不超过 80 字。".into() };
        }
        let match_mode = match input.str("match_mode").unwrap_or("broad").trim().to_ascii_lowercase().as_str() {
            "exact" | "e" | "2" | "精确" | "精确匹配" => "exact",
            _ => "broad",
        }
        .to_string();
        let target_chat = input.str("target_chat").unwrap_or("").trim().to_string();
        if ad_kind_is_external(&slot.kind) && !target_chat.is_empty() && !ad_target_chat_valid(&target_chat) {
            return ActionOutcome::Notice { text: "目标须为数字群 ID 或 @频道/群组用户名。".into() };
        }
        let content = input.str("content").unwrap_or("").trim().to_string();
        if content.chars().count() > 1000 {
            return ActionOutcome::Notice { text: "广告文案不超过 1000 字。".into() };
        }
        if env.preview() {
            return ActionOutcome::Notice { text: "预览：将提交广告订单（未写入）。".into() };
        }
        let draft = AdOrderDraft {
            slot_id: slot.id,
            request_key: format!("{}-{}", env.uid, Utc::now().timestamp_millis()),
            title,
            target_url,
            keyword,
            content,
            match_mode,
            is_nsfw: false,
            target_chat,
            rank_position: None,
            ..Default::default()
        };
        match env.ctx.storage().create_ad_order(env.uid, &draft).await {
            Ok(order) => match render_ad_order_page(env, order.id).await {
                Some(page) => ActionOutcome::Page(page),
                None => ActionOutcome::Notice {
                    text: "订单已创建，但订单页暂时无法显示，请返回广告中心查看。".into(),
                },
            },
            Err(e) => ActionOutcome::Notice { text: format!("下单失败：{e}") },
        }
    })
}

/// 修改广告创意：输入由 flow 送来（`Ask(title) → Ask(url) → Call`）。
pub(super) fn order_edit<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        if input.bool("cancel") == Some(true) {
            return ActionOutcome::ReplaceText("已取消广告创意修改。".into());
        }
        let Some(order_id) = input.i64("order_id") else {
            return ActionOutcome::Notice { text: "订单参数无效。".into() };
        };
        let Some(order) = env
            .ctx
            .storage()
            .get_ad_order(order_id)
            .await
            .ok()
            .flatten()
            .filter(|o| o.owner_tg_uid == env.uid)
        else {
            return ActionOutcome::Notice { text: "订单不存在或无权查看。".into() };
        };
        if !matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
            return ActionOutcome::Notice { text: "订单已进入投放或终结，不能修改创意。".into() };
        }
        let title = input.str("title").map(str::trim).filter(|s| !s.is_empty()).unwrap_or(order.title.as_str());
        if title.chars().count() > 80 {
            return ActionOutcome::Notice { text: "广告标题需为 1–80 字。".into() };
        }
        let target_url = input.str("url").map(str::trim).filter(|s| !s.is_empty()).unwrap_or(order.target_url.as_str());
        if !(target_url.starts_with("https://") || target_url.starts_with("http://")) || target_url.chars().count() > 500 {
            return ActionOutcome::Notice { text: "链接需以 http:// 或 https:// 开头，且不超过 500 字。".into() };
        }
        if env.preview() {
            return ActionOutcome::Notice { text: "预览：将保存广告创意修改（未写入）。".into() };
        }
        match env
            .ctx
            .storage()
            .update_ad_order_creative(order_id, env.uid, title, target_url, &order.content)
            .await
        {
            Ok(Some(_)) => match render_ad_order_page(env, order_id).await {
                Some(page) => ActionOutcome::Page(page),
                None => ActionOutcome::Notice { text: "创意已保存，但订单页暂时无法显示。".into() },
            },
            Ok(None) => ActionOutcome::Notice { text: "订单不存在或无权查看。".into() },
            Err(e) => ActionOutcome::Notice { text: format!("保存失败：{e}") },
        }
    })
}

pub(super) fn order_view<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Notice { text: "订单参数无效。".into() }; };
        match render_ad_order_page(env, order_id).await {
            Some(page) => ActionOutcome::Page(page),
            None => ActionOutcome::Notice { text: "订单不存在或无权查看。".into() },
        }
    })
}

pub(super) fn order_recharge<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Notice { text: "订单参数无效。".into() }; };
        let owned = env.ctx.storage().get_ad_order(order_id).await.ok().flatten()
            .is_some_and(|order| order.owner_tg_uid == env.uid);
        if !owned { return ActionOutcome::Notice { text: "订单不存在或无权查看。".into() }; }
        ActionOutcome::Page(crate::result_views::ads::ad_order_recharge_view(order_id))
    })
}

pub(super) async fn pay_ad_order_outcome(env: &ActionEnv<'_>, order_id: i64) -> ActionOutcome {
    let Some(order) = env.ctx.storage().get_ad_order(order_id).await.ok().flatten() else {
        return ActionOutcome::Notice { text: "订单不存在或无权查看。".into() };
    };
    if order.owner_tg_uid != env.uid {
        return ActionOutcome::Notice { text: "订单不存在或无权查看。".into() };
    }
    if env.preview() {
        return ActionOutcome::Notice { text: format!("预览：将支付广告订单 #{order_id}（未扣款）") };
    }
    match env.ctx.storage().pay_ad_order(order_id, env.uid).await {
        Ok(_) => match render_ad_order_page(env, order_id).await {
            Some(page) => ActionOutcome::Page(page),
            None => ActionOutcome::Notice { text: "支付成功，但订单页暂时无法显示。".into() },
        },
        Err(SousouError::InsufficientBalance { required, available }) => {
            let text = format!(
                "营销余额不足：需要 {} USDT，当前 {} USDT，请先充值。",
                crate::view_support::fmt_usdt2(required), crate::view_support::fmt_usdt2(available)
            );
            match render_ad_order_page(env, order_id).await {
                Some(page) => ActionOutcome::NoticeThenPage { text, page },
                None => ActionOutcome::Notice { text },
            }
        }
        Err(e) => ActionOutcome::Notice { text: format!("支付失败：{e}") },
    }
}

pub(super) fn order_pay<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(order_id) = input.i64("order_id") else { return ActionOutcome::Notice { text: "订单参数无效。".into() }; };
        pay_ad_order_outcome(env, order_id).await
    })
}
