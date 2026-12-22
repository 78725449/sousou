//! 广告下单与创意编辑会话模块。
//! 从 handlers.rs 按营销用例纵切；共享 Bot 运行时类型由父模块提供。

use super::*;

// ---------------------------------------------------------------------------
// 营销中心 · 广告下单（ad_slots → ad_orders，统一状态机）
// ---------------------------------------------------------------------------

const AD_ORDER_DRAFT_PREFIX: &str = "ad_order_draft:";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct AdOrderFlowState {
    slot_id: i64,
    request_key: String,
    step: String,
    title: String,
    target_url: String,
    keyword: String,
    match_mode: String,
    target_chat: String,
    content: String,
    /// 非空表示这是对已有订单的支付后创意编辑，不创建新订单。
    #[serde(default)]
    edit_order_id: Option<i64>,
}

fn ad_order_draft_key(uid: i64) -> String {
    format!("{AD_ORDER_DRAFT_PREFIX}{uid}")
}

pub(super) async fn load_ad_order_draft(ctx: &BotRuntimeContext, uid: i64) -> Option<AdOrderFlowState> {
    let value = ctx
        .engine
        .storage
        .get_setting(&ad_order_draft_key(uid))
        .await
        .ok()
        .flatten()?;
    if value.is_null() || value.as_object().is_some_and(|o| o.is_empty()) {
        return None;
    }
    serde_json::from_value(value).ok()
}

async fn save_ad_order_draft(ctx: &BotRuntimeContext, uid: i64, state: &AdOrderFlowState) -> bool {
    let Ok(value) = serde_json::to_value(state) else {
        return false;
    };
    ctx.engine
        .storage
        .put_setting(&ad_order_draft_key(uid), &value)
        .await
        .is_ok()
}

pub(crate) async fn clear_ad_order_draft(ctx: &BotRuntimeContext, uid: i64) {
    let _ = ctx
        .engine
        .storage
        .put_setting(&ad_order_draft_key(uid), &serde_json::json!({}))
        .await;
}

pub(super) fn ad_order_step_before_external(slot: &AdSlot) -> &'static str {
    if ad_kind_is_external(&slot.kind) {
        if slot.target_chat.trim().is_empty() {
            "target_chat"
        } else {
            "content"
        }
    } else {
        "confirm"
    }
}

pub(super) fn ad_order_step_after_keyword(slot: &AdSlot, keyword: &str) -> &'static str {
    if !keyword.trim().is_empty() && ad_kind_uses_keyword(&slot.kind) {
        "match_mode"
    } else {
        ad_order_step_before_external(slot)
    }
}

fn ad_order_cancel_markup(request_key: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        "取消下单",
        format!("a:ads.center:cancel:{request_key}"),
    )]])
}

fn ad_order_prompt(step: &str, slot: &AdSlot, state: &AdOrderFlowState) -> String {
    let editing = state.edit_order_id.is_some();
    let body = match step {
        "title" if editing => "✏️ <b>修改广告创意 · 标题</b>\n\n请输入广告标题（1–80 字）：".to_string(),
        "title" => "📝 <b>广告下单 · 标题</b>\n\n请输入广告标题（1–80 字）：".to_string(),
        "url" if editing => "✏️ <b>修改广告创意 · 链接</b>\n\n请输入跳转链接（以 http:// 或 https:// 开头）：".to_string(),
        "url" => "🔗 <b>广告下单 · 链接</b>\n\n请输入跳转链接（以 http:// 或 https:// 开头）：".to_string(),
        "keyword" if ad_kind_requires_keyword(&slot.kind) => {
            format!(
                "🔑 <b>广告下单 · 关键词</b>\n\n请输入「{}」的触发关键词/品牌词：",
                html_escape(ad_kind_label(&slot.kind))
            )
        }
        "keyword" => "🔑 <b>广告下单 · 关键词（可选）</b>\n\n请输入触发关键词；发送 <code>-</code> 表示全站投放：".to_string(),
        "match_mode" => {
            let current = if state.match_mode == "exact" { "精确匹配" } else { "模糊匹配" };
            format!(
                "🎯 <b>广告下单 · 匹配方式</b>\n\n当前：{current}\n发送 <code>1</code> 使用模糊匹配，<code>2</code> 使用精确匹配："
            )
        }
        "target_chat" => "📌 <b>广告下单 · 投放目标</b>\n\n请输入目标群/频道的数字 ID 或 @用户名：".to_string(),
        "content" => "✍️ <b>广告下单 · 文案（可选）</b>\n\n请输入广告文案；发送 <code>-</code> 跳过：".to_string(),
        _ => "🧾 <b>请确认广告订单</b>".to_string(),
    };
    format!("{body}\n\n发送 /cancel 或点下方按钮取消。")
}

fn ad_order_confirm_text(slot: &AdSlot, state: &AdOrderFlowState, wallet: &WalletAccount) -> String {
    let mut lines = vec![
        "🧾 <b>请确认广告订单</b>\n".to_string(),
        format!("广告位：{}", html_escape(&slot.name)),
        format!("类型：{}", html_escape(ad_kind_label(&slot.kind))),
        format!("标题：{}", html_escape(&state.title)),
        format!("链接：{}", html_escape(&state.target_url)),
    ];
    if !state.keyword.trim().is_empty() {
        let mode = if state.match_mode == "exact" { "精确匹配" } else { "模糊匹配" };
        lines.push(format!(
            "关键词：{}（{mode}）",
            html_escape(state.keyword.trim())
        ));
    } else if ad_kind_uses_keyword(&slot.kind) {
        lines.push("关键词：全站投放".to_string());
    }
    if ad_kind_is_external(&slot.kind) {
        let target = if state.target_chat.trim().is_empty() {
            slot.target_chat.trim()
        } else {
            state.target_chat.trim()
        };
        lines.push(format!("投放目标：{}", html_escape(target)));
        if !state.content.trim().is_empty() {
            lines.push(format!("广告文案：{}", html_escape(state.content.trim())));
        }
    }
    lines.push(format!("投放时长：{} 天", slot.duration_days));
    lines.push(format!("应付金额：<code>{} USDT</code>", fmt_usdt2(slot.price_cents)));
    lines.push(format!("当前营销余额：<code>{} USDT</code>", fmt_usdt2(wallet.ad_balance_cents)));
    lines.push("\n提交订单后可在订单确认页支付；余额不足时先充值，返回订单即可继续支付。".to_string());
    lines.push("支付后进入人工审核；驳回时全额退回营销余额。".to_string());
    lines.join("\n")
}

fn ad_order_edit_confirm_text(state: &AdOrderFlowState) -> String {
    format!(
        "✏️ <b>确认修改广告创意</b>\n\n订单编号：<code>#{}</code>\n标题：{}\n链接：{}\n\n保存后立即回到订单页，不会重新扣款；若订单仍在审核前，将按新创意进入审核。",
        state.edit_order_id.unwrap_or(0),
        html_escape(&state.title),
        html_escape(&state.target_url),
    )
}

async fn send_ad_order_prompt(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat_id: ChatId,
    uid: i64,
    slot: &AdSlot,
    state: &AdOrderFlowState,
) -> std::result::Result<(), teloxide::RequestError> {
    ctx.inputs.remove(uid);
    if state.step == "confirm" {
        let wallet = ctx.engine.storage.get_wallet(uid).await.unwrap_or_default();
        let text = if state.edit_order_id.is_some() {
            ad_order_edit_confirm_text(state)
        } else {
            ad_order_confirm_text(slot, state, &wallet)
        };
        let submit_label = if state.edit_order_id.is_some() {
            "📝 保存修改"
        } else {
            "📝 提交订单"
        };
        let markup = InlineKeyboardMarkup::new(vec![vec![
            InlineKeyboardButton::callback(
                submit_label,
                format!("a:ads.center:confirm:{}", state.request_key),
            ),
            InlineKeyboardButton::callback(
                "取消",
                format!("a:ads.center:cancel:{}", state.request_key),
            ),
        ]]);
        bot.send_message(chat_id, text)
            .parse_mode(ParseMode::Html)
            .disable_link_preview(true)
            .reply_markup(markup)
            .await?;
        return Ok(());
    }
    let text = ad_order_prompt(&state.step, slot, state);
    let sent = bot
        .send_message(chat_id, text)
        .parse_mode(ParseMode::Html)
        .disable_link_preview(true)
        .reply_markup(ad_order_cancel_markup(&state.request_key))
        .await?;
    ctx.inputs.prune(INPUT_TTL);
    ctx.inputs.set(
        uid,
        PendingInput::new(InputKind::AdOrderDraft, chat_id.0, sent.id.0),
    );
    Ok(())
}

async fn answer_ad_order_alert(bot: &TgBot, q: &CallbackQuery, text: impl Into<String>) {
    let _ = bot
        .answer_callback_query(q.id.clone())
        .text(text.into())
        .show_alert(true)
        .await;
}

pub(crate) async fn ad_order_start(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    slot_id: i64,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let Some(message) = q.regular_message() else {
        answer_ad_order_alert(bot, q, "请私聊机器人购买广告。").await;
        return Ok(());
    };
    if !message.chat.is_private() {
        answer_ad_order_alert(bot, q, "请私聊机器人购买广告。").await;
        return Ok(());
    }
    let Some(slot) = ctx.engine.storage.get_ad_slot(slot_id).await.ok().flatten() else {
        answer_ad_order_alert(bot, q, "广告位不存在或已下线。").await;
        return Ok(());
    };
    if !slot.enabled {
        answer_ad_order_alert(bot, q, "该广告位暂未开放购买。").await;
        return Ok(());
    }
    // 不再在进入下单向导前拦截余额：先完成订单，再在订单确认页按余额显示立即支付 / 立即充值。
    let state = AdOrderFlowState {
        slot_id: slot.id,
        request_key: uuid::Uuid::new_v4().to_string(),
        step: "title".to_string(),
        match_mode: "broad".to_string(),
        ..Default::default()
    };
    if !save_ad_order_draft(ctx, uid, &state).await {
        answer_ad_order_alert(bot, q, "下单会话保存失败，请稍后重试。").await;
        return Ok(());
    }
    let _ = bot.answer_callback_query(q.id.clone()).await;
    send_ad_order_prompt(bot, ctx, message.chat.id, uid, &slot, &state).await?;
    Ok(())
}

pub(crate) async fn ad_order_cancel(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    expected_key: Option<&str>,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    if let (Some(expected), Some(state)) = (
        expected_key.filter(|k| !k.is_empty()),
        load_ad_order_draft(ctx, uid).await,
    ) {
        if state.request_key != expected {
            answer_ad_order_alert(bot, q, "该下单会话已失效，请使用最新消息。").await;
            return Ok(());
        }
    }
    ctx.inputs.remove(uid);
    clear_ad_order_draft(ctx, uid).await;
    let _ = bot.answer_callback_query(q.id.clone()).await;
    if let Some(message) = q.regular_message() {
        let markup = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
            "↩️ 广告中心",
            "a:ads.center",
        )]]);
        let _ = bot
            .edit_message_text(message.chat.id, message.id, "已取消广告下单。")
            .reply_markup(markup)
            .await;
    }
    Ok(())
}

/// 支付后 / 审核前编辑已有订单创意：复用 ad_orders 的 title/target_url/content，不新建订单。
pub(crate) async fn ad_order_creative_start(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    order_id: i64,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let Some(message) = q.regular_message() else {
        answer_ad_order_alert(bot, q, "请私聊机器人修改广告创意。").await;
        return Ok(());
    };
    if !message.chat.is_private() {
        answer_ad_order_alert(bot, q, "请私聊机器人修改广告创意。").await;
        return Ok(());
    }
    let Some(order) = ctx
        .engine
        .storage
        .get_ad_order(order_id)
        .await
        .ok()
        .flatten()
        .filter(|o| o.owner_tg_uid == uid)
    else {
        answer_ad_order_alert(bot, q, "订单不存在或无权查看。").await;
        return Ok(());
    };
    if !matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
        answer_ad_order_alert(bot, q, "订单已进入投放或终结，不能修改创意。").await;
        return Ok(());
    }
    let Some(slot) = ctx.engine.storage.get_ad_slot(order.slot_id).await.ok().flatten() else {
        answer_ad_order_alert(bot, q, "广告位不存在或已下线。").await;
        return Ok(());
    };
    let state = AdOrderFlowState {
        slot_id: order.slot_id,
        request_key: format!("edit:{}", order.id),
        step: "title".to_string(),
        title: order.title,
        target_url: order.target_url,
        keyword: order.keyword,
        match_mode: order.match_mode,
        target_chat: order.target_chat,
        content: order.content,
        edit_order_id: Some(order.id),
    };
    if !save_ad_order_draft(ctx, uid, &state).await {
        answer_ad_order_alert(bot, q, "编辑会话保存失败，请稍后重试。").await;
        return Ok(());
    }
    let _ = bot.answer_callback_query(q.id.clone()).await;
    send_ad_order_prompt(bot, ctx, message.chat.id, uid, &slot, &state).await?;
    Ok(())
}

pub(crate) async fn ad_order_confirm(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    expected_key: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let Some(message) = q.regular_message() else {
        answer_ad_order_alert(bot, q, "请私聊机器人完成广告下单。").await;
        return Ok(());
    };
    if !message.chat.is_private() {
        answer_ad_order_alert(bot, q, "请私聊机器人完成广告下单。").await;
        return Ok(());
    }
    let Some(state) = load_ad_order_draft(ctx, uid).await else {
        answer_ad_order_alert(bot, q, "下单会话已失效，请重新选择广告位。").await;
        return Ok(());
    };
    if !expected_key.is_empty() && state.request_key != expected_key {
        answer_ad_order_alert(bot, q, "该确认按钮已失效，请使用最新的确认消息。").await;
        return Ok(());
    }
    if state.step != "confirm" {
        answer_ad_order_alert(bot, q, "请先完成当前下单步骤。").await;
        return Ok(());
    }
    let Some(slot) = ctx.engine.storage.get_ad_slot(state.slot_id).await.ok().flatten() else {
        clear_ad_order_draft(ctx, uid).await;
        answer_ad_order_alert(bot, q, "广告位不存在或已下线。").await;
        return Ok(());
    };
    if let Some(order_id) = state.edit_order_id {
        ctx.inputs.remove(uid);
        clear_ad_order_draft(ctx, uid).await;
        match ctx
            .engine
            .storage
            .update_ad_order_creative(
                order_id,
                uid,
                &state.title,
                &state.target_url,
                &state.content,
            )
            .await
        {
            Ok(Some(_)) => {
                let _ = bot.answer_callback_query(q.id.clone()).await;
                if let Some(page) = render_ad_order_page(ctx, uid, order_id).await {
                    let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                    show_callback_page(bot, q, &text, kb).await;
                } else {
                    answer_ad_order_alert(bot, q, "创意已保存，但订单页暂时无法显示。").await;
                }
            }
            Ok(None) => answer_ad_order_alert(bot, q, "订单不存在或无权查看。").await,
            Err(e) => answer_ad_order_alert(bot, q, format!("保存失败：{e}")).await,
        }
        return Ok(());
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
    match ctx.engine.storage.create_ad_order(uid, &draft).await {
        Ok(order) => {
            ctx.inputs.remove(uid);
            clear_ad_order_draft(ctx, uid).await;
            if let Some(page) = render_ad_order_page(ctx, uid, order.id).await {
                let _ = bot.answer_callback_query(q.id.clone()).await;
                let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                show_callback_page(bot, q, &text, kb).await;
            } else {
                answer_ad_order_alert(bot, q, "订单已创建，但订单页暂时无法显示，请返回广告中心查看。").await;
            }
        }
        Err(e) => {
            ctx.inputs.remove(uid);
            clear_ad_order_draft(ctx, uid).await;
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let text = format!(
                "❌ <b>下单失败</b>\n\n{}\n\n请返回广告中心重新选择广告位。",
                html_escape(&e.to_string())
            );
            let markup = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
                "↩️ 广告中心",
                "a:ads.center",
            )]]);
            let _ = bot
                .edit_message_text(message.chat.id, message.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(markup)
                .await;
        }
    }
    Ok(())
}

/// 待支付订单点击「立即支付」：统一调用 `pay_ad_order`，余额不足时刷新订单页显示「立即充值」。
pub(crate) async fn ad_order_pay(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    order_id: i64,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let Some(message) = q.regular_message() else {
        answer_ad_order_alert(bot, q, "请私聊机器人完成广告支付。").await;
        return Ok(());
    };
    if !message.chat.is_private() {
        answer_ad_order_alert(bot, q, "请私聊机器人完成广告支付。").await;
        return Ok(());
    }
    match ctx.engine.storage.pay_ad_order(order_id, uid).await {
        Ok(_) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if let Some(page) = render_ad_order_page(ctx, uid, order_id).await {
                let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                show_callback_page(bot, q, &text, kb).await;
            } else {
                answer_ad_order_alert(bot, q, "订单不存在或已失效。").await;
            }
        }
        Err(SousouError::InsufficientBalance { required, available }) => {
            answer_ad_order_alert(
                bot,
                q,
                format!(
                    "营销余额不足：需要 {} USDT，当前 {} USDT，请先充值。",
                    fmt_usdt2(required),
                    fmt_usdt2(available)
                ),
            )
            .await;
            if let Some(page) = render_ad_order_page(ctx, uid, order_id).await {
                let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                show_callback_page(bot, q, &text, kb).await;
            }
        }
        Err(e) => {
            answer_ad_order_alert(bot, q, format!("支付失败：{}", e)).await;
            if let Some(page) = render_ad_order_page(ctx, uid, order_id).await {
                let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                show_callback_page(bot, q, &text, kb).await;
            }
        }
    }
    Ok(())
}

const AD_RECHARGE_RETURN_PREFIX: &str = "ad_recharge_return:";

pub(crate) async fn set_recharge_return_order(
    ctx: &BotRuntimeContext,
    uid: i64,
    order_id: Option<i64>,
) {
    let key = format!("{AD_RECHARGE_RETURN_PREFIX}{uid}");
    let value = order_id.map(|id| serde_json::json!(id)).unwrap_or(serde_json::json!(null));
    let _ = ctx.engine.storage.put_setting(&key, &value).await;
}

pub(crate) async fn take_recharge_return_order(ctx: &BotRuntimeContext, uid: i64) -> Option<i64> {
    let key = format!("{AD_RECHARGE_RETURN_PREFIX}{uid}");
    let value = ctx.engine.storage.get_setting(&key).await.ok().flatten();
    let _ = ctx
        .engine
        .storage
        .put_setting(&key, &serde_json::json!(null))
        .await;
    value.and_then(|v| v.as_i64())
}

pub(super) async fn ad_order_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
    raw: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let Some(mut state) = load_ad_order_draft(ctx, uid).await else {
        ctx.inputs.remove(uid);
        bot.send_message(msg.chat.id, "广告下单会话已失效，请返回广告中心重新选择。")
            .await?;
        return Ok(());
    };
    let Some(slot) = ctx.engine.storage.get_ad_slot(state.slot_id).await.ok().flatten() else {
        ctx.inputs.remove(uid);
        clear_ad_order_draft(ctx, uid).await;
        bot.send_message(msg.chat.id, "广告位不存在或已下线。").await?;
        return Ok(());
    };
    if !slot.enabled {
        ctx.inputs.remove(uid);
        clear_ad_order_draft(ctx, uid).await;
        bot.send_message(msg.chat.id, "该广告位暂未开放购买。").await?;
        return Ok(());
    }
    let text = raw.trim();
    let mut error: Option<&'static str> = None;
    match state.step.as_str() {
        "title" => {
            if text.is_empty() || text.chars().count() > 80 {
                error = Some("广告标题需为 1–80 字。");
            } else {
                state.title = text.to_string();
                state.step = "url".to_string();
            }
        }
        "url" => {
            if text.is_empty()
                || text.chars().count() > 500
                || !(text.starts_with("https://") || text.starts_with("http://"))
            {
                error = Some("链接需以 http:// 或 https:// 开头，且不超过 500 字。");
            } else {
                state.target_url = text.to_string();
                state.step = if state.edit_order_id.is_some() {
                    "confirm".to_string()
                } else if ad_kind_uses_keyword(&slot.kind) {
                    "keyword".to_string()
                } else {
                    ad_order_step_before_external(&slot).to_string()
                };
            }
        }
        "keyword" => {
            let keyword = if text == "-" { "" } else { text };
            if ad_kind_requires_keyword(&slot.kind) && keyword.is_empty() {
                error = Some("该广告位必须填写关键词/品牌词。");
            } else if keyword.chars().count() > 80 {
                error = Some("关键词不超过 80 字。");
            } else {
                state.keyword = keyword.to_string();
                state.step = ad_order_step_after_keyword(&slot, keyword).to_string();
            }
        }
        "match_mode" => {
            let mode = match text.to_ascii_lowercase().as_str() {
                "1" | "模糊" | "broad" | "b" => Some("broad"),
                "2" | "精确" | "exact" | "e" => Some("exact"),
                _ => None,
            };
            if let Some(mode) = mode {
                state.match_mode = mode.to_string();
                state.step = ad_order_step_before_external(&slot).to_string();
            } else {
                error = Some("请发送 1（模糊匹配）或 2（精确匹配）。");
            }
        }
        "target_chat" => {
            if !ad_target_chat_valid(text) {
                error = Some("目标须为数字群 ID 或 @频道/群组用户名。");
            } else {
                state.target_chat = text.to_string();
                state.step = "content".to_string();
            }
        }
        "content" => {
            let content = if text == "-" { "" } else { text };
            if content.chars().count() > 1000 {
                error = Some("广告文案不超过 1000 字。");
            } else {
                state.content = content.to_string();
                state.step = "confirm".to_string();
            }
        }
        _ => {
            ctx.inputs.remove(uid);
            clear_ad_order_draft(ctx, uid).await;
            bot.send_message(msg.chat.id, "下单状态异常，请返回广告中心重新开始。")
                .await?;
            return Ok(());
        }
    }
    if let Some(message) = error {
        ctx.inputs.remove(uid);
        let prompt = format!(
            "⚠️ {message}\n\n{}",
            ad_order_prompt(&state.step, &slot, &state)
        );
        let sent = bot
            .send_message(msg.chat.id, prompt)
            .parse_mode(ParseMode::Html)
            .disable_link_preview(true)
            .reply_markup(ad_order_cancel_markup(&state.request_key))
            .await?;
        ctx.inputs.set(
            uid,
            PendingInput::new(InputKind::AdOrderDraft, msg.chat.id.0, sent.id.0),
        );
        return Ok(());
    }
    if !save_ad_order_draft(ctx, uid, &state).await {
        ctx.inputs.remove(uid);
        bot.send_message(msg.chat.id, "下单会话保存失败，请稍后重试。").await?;
        return Ok(());
    }
    send_ad_order_prompt(bot, ctx, msg.chat.id, uid, &slot, &state).await?;
    Ok(())
}
