//! 用户交互流程模块：充值与充值单、提现、举报、收录提交。
//! 从 handlers.rs 按交互流程用例纵切，父模块按原路径重新导出共享 helper。

use super::*;

pub(crate) async fn send_recharge_order(
    bot: &TgBot,
    payment: &sousou_payments::PaymentService,
    chat_id: ChatId,
    user_id: i64,
    cents: i64,
    edit_message: Option<MessageId>,
    return_order: Option<i64>,
) -> std::result::Result<(), teloxide::RequestError> {
    match payment.create_order(user_id, cents).await {
        Ok(order) => {
            let url = order.payment_url.clone().unwrap_or_default();
            let mut rows = Vec::new();
            if let Ok(parsed) = Url::parse(&url) {
                rows.push(vec![InlineKeyboardButton::url("💳 打开收银台", parsed)]);
            }
            if let Some(order_id) = return_order {
                rows.push(vec![InlineKeyboardButton::callback(
                    "↩️ 返回广告订单",
                    format!("a:ads.center:order:{order_id}"),
                )]);
            }
            let expires = order
                .expires_at
                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_else(|| "以收银台显示为准".to_string());
            let text = format!(
                "🧾 <b>支付订单已创建</b>\n订单号：<code>{}</code>\n金额：<code>${:.2}</code>\n到期：{}\n\n支付成功后会自动记入营销余额，可在「我的」菜单查看。",
                order.order_id,
                order.amount_cents as f64 / 100.0,
                expires
            );
            let markup = (!rows.is_empty()).then(|| InlineKeyboardMarkup::new(rows));
            if let Some(message_id) = edit_message {
                let mut edit = bot
                    .edit_message_text(chat_id, message_id, text.clone())
                    .parse_mode(ParseMode::Html);
                if let Some(kb) = markup.clone() {
                    edit = edit.reply_markup(kb);
                }
                if edit.await.is_ok() {
                    return Ok(());
                }
            }
            let mut request = bot
                .send_message(chat_id, text)
                .parse_mode(ParseMode::Html);
            if let Some(kb) = markup {
                request = request.reply_markup(kb);
            }
            request.await?;
        }
        Err(e) => {
            bot.send_message(chat_id, format!("⚠️ 创建支付订单失败：{e}"))
                .await?;
        }
    }
    Ok(())
}

/// Parses a user-supplied recharge amount into USDT cents.
/// Accepts 12.5, $12.5, 20 USDT, 20usdt and 1,000.5; rejects zero/negative/NaN.
pub(crate) fn parse_recharge_amount(raw: &str) -> Option<i64> {
    let token = raw.split_whitespace().next()?.trim();
    let cleaned = token
        .trim_start_matches('$')
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .replace(',', "");
    let amount: f64 = cleaned.parse().ok()?;
    if !amount.is_finite() || amount <= 0.0 {
        return None;
    }
    let cents = (amount * 100.0).round() as i64;
    (cents > 0).then_some(cents)
}

/// Infers the payout chain from a receiving address: TRON base58 (`T` + 33 chars) or
/// TON (raw `0:<64 hex>` / user-friendly 48-char base64url).
pub(crate) fn withdrawal_chain_for_address(addr: &str) -> Option<&'static str> {
    const B58: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    if addr.len() == 34 && addr.starts_with('T') && addr.chars().all(|c| B58.contains(c)) {
        return Some("TRC20");
    }
    if let Some(hex) = addr.strip_prefix("0:").or_else(|| addr.strip_prefix("-1:")) {
        if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some("TON");
        }
    }
    if addr.len() == 48
        && addr
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '+' || c == '/')
    {
        return Some("TON");
    }
    None
}

pub(crate) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(crate) async fn withdraw_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    user_id: i64,
    input: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let min_usdt = ctx.withdraw_min_cents as f64 / 100.0;
    let usage = format!(
        "🏦 <b>收益提现</b>\n请发送：<code>金额 收款地址</code>（例如 <code>10 T...</code>）\n• 支持 USDT-TRC20 与 TON\n• 单笔最低 <code>${:.2}</code>\n• 提交后冻结对应收益，管理员审核通过后打款\n• 发 /cancel 取消",
        min_usdt
    );
    let mut parts = input.split_whitespace();
    let (Some(amount_str), Some(address)) = (parts.next(), parts.next()) else {
        bot.send_message(msg.chat.id, usage).parse_mode(ParseMode::Html).await?;
        return Ok(());
    };
    let amount_cents = amount_str
        .trim_start_matches('$')
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| (v * 100.0).round() as i64);
    let Some(amount_cents) = amount_cents else {
        bot.send_message(msg.chat.id, usage).parse_mode(ParseMode::Html).await?;
        return Ok(());
    };
    if amount_cents < ctx.withdraw_min_cents {
        bot.send_message(
            msg.chat.id,
            format!("⚠️ 单笔最低提现 <code>${:.2}</code>。", min_usdt),
        )
        .parse_mode(ParseMode::Html)
        .await?;
        return Ok(());
    }
    let Some(chain) = withdrawal_chain_for_address(address) else {
        bot.send_message(
            msg.chat.id,
            "⚠️ 收款地址格式无法识别：请填写 USDT-TRC20（T 开头 34 位）或 TON 地址。",
        )
        .await?;
        return Ok(());
    };
    let reply = match ctx
        .engine
        .storage
        .create_withdrawal(user_id, amount_cents, chain, address)
        .await
    {
        Ok(req) => format!(
            "✅ 提现申请 <code>#{}</code> 已提交：<code>${:.2}</code> → {} <code>{}</code>\n已冻结对应收益，审核打款后会在后台标记完成。",
            req.id,
            req.amount_cents as f64 / 100.0,
            req.chain,
            html_escape(&req.address),
        ),
        Err(SousouError::InsufficientBalance { available, .. }) => format!(
            "⚠️ 可提现收益不足，当前可提 <code>${:.2}</code>。",
            available as f64 / 100.0
        ),
        Err(e) => {
            tracing::warn!("withdrawal request failed: {e}");
            "⚠️ 提现申请提交失败，请稍后重试。".to_string()
        }
    };
    bot.send_message(msg.chat.id, reply).parse_mode(ParseMode::Html).await?;
    Ok(())
}

pub(crate) async fn report_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
    body: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let (target, reason) = match body.split_once(char::is_whitespace) {
        Some((t, r)) => (t.trim(), r.trim()),
        None => (body, ""),
    };
    let reply = match ctx.engine.storage.create_report(Some(uid), target, reason).await {
        Ok(id) => format!("✅ 感谢反馈，举报 <code>#{id}</code> 已进入风控审核队列。"),
        Err(e) => {
            tracing::warn!("failed to store report: {e}");
            "⚠️ 举报暂时提交失败，请稍后重试。".to_string()
        }
    };
    bot.send_message(msg.chat.id, reply).parse_mode(ParseMode::Html).await?;
    Ok(())
}

const MAX_SUBMIT_TARGETS_PER_MESSAGE: usize = 10;

fn extract_entity_urls(text: &str, entities: &[teloxide::types::MessageEntity]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for entity in teloxide::types::MessageEntityRef::parse(text, entities) {
        let raw = match entity.kind() {
            teloxide::types::MessageEntityKind::TextLink { url } => url.as_str().to_string(),
            teloxide::types::MessageEntityKind::Url => entity.text().to_string(),
            _ => continue,
        };
        let raw = raw.trim().to_string();
        if !raw.is_empty() && seen.insert(raw.clone()) {
            out.push(raw);
        }
    }
    out
}

fn message_entity_urls(msg: &Message) -> Vec<String> {
    if let (Some(text), Some(entities)) = (msg.text(), msg.entities()) {
        return extract_entity_urls(text, entities);
    }
    if let (Some(caption), Some(entities)) = (msg.caption(), msg.caption_entities()) {
        return extract_entity_urls(caption, entities);
    }
    Vec::new()
}

/// 统一入口候选：明文与 MessageEntity URL 一起解析，规范化用户名/邀请链接并按目标去重。
pub(crate) fn submit_targets_from_input(
    target_str: &str,
    entity_urls: &[String],
) -> Vec<SnowballTarget> {
    let mut targets: Vec<SnowballTarget> =
        sousou_core::extract_link_candidates(target_str, entity_urls)
            .into_iter()
            .filter_map(|link| {
                let username = link.username;
                if let Some(hash) = username.strip_prefix('+') {
                    Some(SnowballTarget::PrivateInviteHash(hash.to_string()))
                } else if username.is_empty() {
                    None
                } else {
                    Some(SnowballTarget::PublicUsername(username))
                }
            })
            .collect();
    if targets.is_empty() {
        if let Some(target) = SnowballTarget::parse_single(target_str) {
            targets.push(target);
        }
    }
    targets
}

pub(crate) async fn submit_target_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
    target_str: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let current_chat = target_str.is_empty()
        && (msg.chat.is_group() || msg.chat.is_supergroup() || msg.chat.is_channel());
    if target_str.is_empty() && !current_chat {
        bot.send_message(
            msg.chat.id,
            "📥 用法：<code>/submit @channel_username</code> 或 <code>/submit https://t.me/+InviteHash</code>",
        )
        .parse_mode(ParseMode::Html)
        .await?;
        return Ok(());
    }

    if current_chat {
        let reply = submit_one_target(bot, ctx, msg, uid, None, true).await;
        bot.send_message(msg.chat.id, reply)
            .parse_mode(ParseMode::Html)
            .await?;
        return Ok(());
    }

    let entity_urls = message_entity_urls(msg);
    let mut safety_input = target_str.to_string();
    for url in &entity_urls {
        safety_input.push('\n');
        safety_input.push_str(url);
    }
    if SafetySentinel::check_text(&safety_input).is_err() {
        bot.send_message(msg.chat.id, "⛔ 触发安全红线规则，拒绝收录。")
            .await?;
        return Ok(());
    }

    let mut targets = submit_targets_from_input(target_str, &entity_urls);
    let mut seen = std::collections::HashSet::new();
    targets.retain(|target| seen.insert(target.canonical_string()));

    let total = targets.len();
    let mut replies = Vec::new();
    if targets.is_empty() {
        replies.push(submit_one_target(bot, ctx, msg, uid, None, false).await);
    } else {
        for target in targets.iter().take(MAX_SUBMIT_TARGETS_PER_MESSAGE) {
            replies.push(submit_one_target(bot, ctx, msg, uid, Some(target), false).await);
        }
        if total > MAX_SUBMIT_TARGETS_PER_MESSAGE {
            replies.push(format!(
                "⚠️ 单条消息最多处理 {} 个收录目标，其余 {} 个未处理，请分批提交。",
                MAX_SUBMIT_TARGETS_PER_MESSAGE,
                total - MAX_SUBMIT_TARGETS_PER_MESSAGE
            ));
        }
    }
    bot.send_message(msg.chat.id, replies.join("\n\n"))
        .parse_mode(ParseMode::Html)
        .await?;
    Ok(())
}

async fn submit_one_target(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
    parsed: Option<&SnowballTarget>,
    current_chat: bool,
) -> String {
    // 前置条件：机器人必须已在目标群/频道，且提交人必须是群主或管理员。
    // 私聊提交只接受公开 @username；群内提交优先使用当前群。
    let target_info = if current_chat {
        None
    } else {
        match parsed {
            Some(SnowballTarget::PublicUsername(u)) => bot.get_chat(format!("@{u}")).await.ok(),
            _ => None,
        }
    };
    let (chat_id, chat_title, chat_username, is_channel) = if current_chat {
        (
            msg.chat.id,
            msg.chat.title().unwrap_or("未命名群组").to_string(),
            msg.chat.username().map(str::to_string),
            msg.chat.is_channel(),
        )
    } else if let Some(info) = target_info {
        (
            info.id,
            info.title().unwrap_or("未命名频道").to_string(),
            info.username().map(str::to_string),
            info.is_channel(),
        )
    } else {
        return "⚠️ 无法从私聊核验目标。请先在目标群/频道内把机器人设为管理员，再在群内发送 <code>/submit</code>；或使用公开的 <code>@username</code>。".to_string();
    };

    let bot_id = bot.get_me().await.map(|m| m.id.0 as i64).unwrap_or(0);
    let bot_admin = bot_id != 0 && is_chat_admin(bot, chat_id, bot_id).await;
    let requester_admin = is_chat_admin(bot, chat_id, uid).await;
    if !bot_admin || !requester_admin {
        return "⛔ 收录前置条件未满足：请先把机器人拉进群组/频道并设为管理员，再由群主或管理员提交。".to_string();
    }

    let Some(username) = chat_username
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    else {
        return "⚠️ 该群组/频道没有公开用户名，暂不能加入日常采集队列。请先设置公开链接后再提交。".to_string();
    };

    let members = bot
        .get_chat_member_count(chat_id)
        .await
        .map(|n| n as i32)
        .unwrap_or(0);
    // 审核记录以主体规范 ID 为主键（与 TgPeer.id / 文档 peer_id / 采集侧一致），
    // Telegram 真实会话 ID 只留在 GroupSettings 里供 Bot API 调用。
    let peer_id = sousou_core::peer_identity::peer_id_for_username(username);
    let full_collected = ctx
        .engine
        .storage
        .find_peer_by_username(username)
        .await
        .ok()
        .flatten()
        .is_some_and(|p| p.is_full_collected());
    if let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(chat_id.0).await {
        if !gs.bot_is_admin {
            gs.bot_is_admin = true;
            gs.collector_state = if full_collected {
                SubjectCollector::ACTIVE.to_string()
            } else {
                SubjectCollector::INACTIVE.to_string()
            };
            gs.collector_verified_at = Some(Utc::now());
            let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
        }
    }

    let existing = ctx
        .engine
        .storage
        .get_admission_review_by_chat(peer_id)
        .await
        .ok()
        .flatten();
    if let Some(existing) = existing {
        if existing.flow_status == "approved" || !existing.tier.is_empty() {
            return "ℹ️ 该群组/频道已经收录，无需重复提交。".to_string();
        }
        if existing.flow_status == "pending_review" || existing.flow_status == "pending_rating" {
            return "⏳ 该群组/频道已提交收录申请，正在等待审核；期间请保持机器人为管理员。".to_string();
        }
    }

    let review = match ctx
        .engine
        .storage
        .upsert_admission_review(&AdmissionReview {
            id: 0,
            chat_id: peer_id,
            chat_username: Some(username.to_string()),
            chat_title: chat_title.clone(),
            kind: if is_channel { "channel" } else { "group" }.to_string(),
            origin: "user_submit".to_string(),
            submitted_by: uid,
            member_count: members,
            bot_admin: true,
            flow_status: "pending_review".to_string(),
            tier: String::new(),
            tier_since: None,
            review_note: String::new(),
            reviewed_by: None,
            reviewed_at: None,
            created_at: None,
            updated_at: None,
            source_bot_username: ctx.endpoint.username.clone(),
            ai_result: serde_json::json!({}),
            human_result: serde_json::json!({}),
            snapshot: serde_json::json!({
                "channel": ctx.endpoint.username.clone(),
                "source": uid,
                "kind": if is_channel { "channel" } else { "group" },
                "chat_title": chat_title,
                "chat_username": username,
                "member_count": members,
                "captured_at": chrono::Utc::now(),
            }),
        })
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return format!("⚠️ 写入审核队列失败：{}", escape_html(&e.to_string()));
        }
    };

    let queue_target = SnowballTarget::PublicUsername(username.to_ascii_lowercase());
    let queued = ctx
        .engine
        .storage
        .enqueue_crawl_task(queue_target.to_crawl_task("owner_submit", 90, Some(uid)))
        .await
        .unwrap_or(false);
    format!(
        "✅ 已提交收录申请 <code>@{}</code>\n📥 已自动加入日常采集队列：{}\n🧾 审核编号：<code>#{}</code>\n审核通过后会按算法权重进入对应榜单。",
        escape_html(username),
        if queued { "已入队" } else { "已在队列/索引中" },
        review.id
    )
}

#[cfg(test)]
mod link_entry_tests {
    use super::*;

    fn entities_from_json(value: serde_json::Value) -> Vec<teloxide::types::MessageEntity> {
        serde_json::from_value(value).expect("valid MessageEntity JSON")
    }

    #[test]
    fn entity_urls_include_text_link_and_url_spans() {
        let text = "点这里 和 https://t.me/beta_chan";
        let entities = entities_from_json(serde_json::json!([
            {"type":"text_link","url":"https://t.me/alpha_chan","offset":0,"length":3},
            {"type":"url","offset":6,"length":22}
        ]));
        let urls = extract_entity_urls(text, &entities);
        assert_eq!(
            urls,
            vec![
                "https://t.me/alpha_chan".to_string(),
                "https://t.me/beta_chan".to_string()
            ]
        );
    }

    #[test]
    fn hidden_text_link_becomes_target_without_visible_url() {
        // "看 " 占 2 个 UTF-16 code unit；"点这里" 占 3 个。
        let text = "看 点这里";
        let entities = entities_from_json(serde_json::json!([
            {"type":"text_link","url":"https://t.me/Hidden_Chan","offset":2,"length":3}
        ]));
        let urls = extract_entity_urls(text, &entities);
        let targets = submit_targets_from_input("点这里", &urls);
        assert_eq!(
            targets,
            vec![SnowballTarget::PublicUsername("hidden_chan".to_string())]
        );
    }

    #[test]
    fn multiple_targets_are_independent_and_deduped() {
        let urls = vec![
            "https://t.me/Beta_Chan".to_string(),
            "t.me/+InviteHashAbCdEf12345".to_string(),
        ];
        let targets = submit_targets_from_input("看 @Alpha_Chan 和 @alpha_chan", &urls);
        assert_eq!(
            targets,
            vec![
                SnowballTarget::PublicUsername("alpha_chan".to_string()),
                SnowballTarget::PublicUsername("beta_chan".to_string()),
                SnowballTarget::PrivateInviteHash("InviteHashAbCdEf12345".to_string()),
            ]
        );
    }
}