//! ????????/????/?????/????????
use super::*;

pub(super) async fn handle_message(
    bot: TgBot,
    msg: Message,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    // 用户克隆 BOT 工作中第一步：校验名称/签名/描述，违规立即停用并通知受益人。
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let is_group = msg.chat.is_group() || msg.chat.is_supergroup();
    // 用户展示资料缓存（昵称 / @username）：每条消息顺手刷新；身份仍是 tg_user_id。
    if let Some(u) = msg.from.as_ref().filter(|u| !u.is_bot) {
        let nickname = {
            let mut parts: Vec<&str> = Vec::new();
            if !u.first_name.trim().is_empty() {
                parts.push(u.first_name.as_str());
            }
            if let Some(last) = u.last_name.as_deref() {
                if !last.trim().is_empty() {
                    parts.push(last);
                }
            }
            parts.join(" ")
        };
        let _ = ctx
            .engine
            .storage
            .upsert_user_profile(&sousou_core::TgUserProfile {
                tg_user_id: u.id.0 as i64,
                username: u.username.clone().unwrap_or_default(),
                nickname,
            })
            .await;
    }
    let actor = crate::render_frame::actor_from_message(
        &msg,
        &ctx,
        if is_group { EntryKind::OwnSearchGroup } else { EntryKind::BotPrivate },
    );
    // 封禁拦截：Bot 入口统一闸门（与 MiniApp / 后台共用 user_bans）。
    if let Some(uid) = msg.from.as_ref().map(|u| u.id.0 as i64).filter(|u| *u > 0) {
        if let Ok(Some(ban)) = ctx.engine.storage.get_user_ban(uid).await {
            if !is_group {
                let _ = bot
                    .send_message(
                        msg.chat.id,
                        format!("⛔ 你的账号已被限制：{}", if ban.reason.is_empty() { "违反平台规则" } else { ban.reason.as_str() }),
                    )
                    .await;
            }
            return Ok(());
        }
    }
    // 群事件去重：Telegram 重投同一消息时不重复触发搜索/欢迎/验证。
    if is_group {
        let key = format!("msg:{}", msg.id.0);
        let fresh = ctx
            .engine
            .storage
            .mark_group_event_once(&ctx.endpoint.username, msg.chat.id.0, &key)
            .await
            .unwrap_or(true);
        if !fresh {
            return Ok(());
        }
    }

    // R-23 group modules: shield words / captcha / welcome.
    if is_group {
        if crate::group_modules::handle_group_message(&bot, &ctx, &msg).await? {
            return Ok(());
        }
    }

    // 主体增量采集：Bot 管理员所在且已全量收录（F/E/D）的群，成员消息（含仅媒体）走同一入库管线。
    // 只归档，不影响群内搜索、封禁、验证与欢迎等原有行为。
    if is_group {
        let _ = crate::collector::archive_incoming_message(&ctx, &msg).await;
    }

    let Some(raw_text) = msg.text() else {
        return Ok(());
    };
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let uid = msg.from.as_ref().map(|u| u.id.0 as i64);

    // 系统级 BOT：私聊转发 @BotFather 的 Token 消息（或直接粘贴纯 Token / 复制整段 BotFather 文本）时，
    // 自动进入克隆绑定流程；无需「开始克隆」按钮，也不会再出现二层克隆提示页。
    if !is_group && ctx.owner_tg_uid.is_none() {
        if let Some(user_id) = uid {
            let forwarded = msg.forward_origin().is_some();
            if crate::sub_bot::looks_like_bot_token_submission(trimmed, forwarded) {
                ctx.inputs.remove(user_id);
                return clone_bot_flow(&bot, &ctx, &msg, user_id, trimmed).await;
            }
        }
    }

    // 群内忽略规则（含命令）：bot / 匿名管理员 / 转发 / via_bot / 编辑消息。
    if is_group {
        let is_bot_sender = msg.from.as_ref().map(|u| u.is_bot).unwrap_or(true);
        if uid.is_none()
            || is_bot_sender
            || msg.sender_chat.is_some()
            || msg.forward_origin().is_some()
            || msg.via_bot.is_some()
            || msg.edit_date().is_some()
        {
            return Ok(());
        }
    }

    let group_search_cmd = if is_group { parse_group_search_command(trimmed) } else { None };

    // 群内搜索门禁（/s /so 命令与普通消息共用同一套门禁）。
    if is_group && (!trimmed.starts_with('/') || group_search_cmd.is_some()) {
        let Some(uid_value) = uid else {
            return Ok(());
        };
        let gs = ctx
            .engine
            .storage
            .get_group_settings(msg.chat.id.0)
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        if !gs.search_enabled {
            if group_search_cmd.is_some() {
                bot.send_message(msg.chat.id, "🔒 群内搜索未开启，群主或管理员可发送 /config 开启。").await?;
            }
            return Ok(());
        }
        let candidate = if let Some(q) = &group_search_cmd {
            q.clone()
        } else if gs.trigger_mode == "prefix" {
            match ctx
                .group_prefixes
                .iter()
                .find_map(|p| trimmed.strip_prefix(p))
            {
                Some(rest) if !rest.trim().is_empty() => rest.trim().to_string(),
                _ => return Ok(()),
            }
        } else if gs.trigger_mode == "off" {
            return Ok(());
        } else {
            trimmed.to_string()
        };
        if gs.search_max_units > 0 && search_text_units(&candidate) > gs.search_max_units as usize {
            let exempt = gs.admin_exempt && is_chat_admin(&bot, msg.chat.id, uid_value).await;
            if !exempt {
                // 超长关键词：能删就删原消息，否则静默忽略。
                let _ = bot.delete_message(msg.chat.id, msg.id).await;
                return Ok(());
            }
        }
        let user_recent = ctx
            .engine
            .storage
            .count_recent_search_tasks_by_user(uid_value, Some(msg.chat.id.0), 60)
            .await
            .unwrap_or(0);
        if gs.search_rate_per_user_min > 0
            && user_recent >= gs.search_rate_per_user_min as i64
        {
            let exempt = gs.admin_exempt && is_chat_admin(&bot, msg.chat.id, uid_value).await;
            if !exempt {
                return Ok(());
            }
        }
        let chat_recent = ctx
            .engine
            .storage
            .count_recent_search_tasks_by_chat(msg.chat.id.0, 60)
            .await
            .unwrap_or(0);
        if gs.search_rate_per_chat_min > 0 && chat_recent >= gs.search_rate_per_chat_min as i64 {
            return Ok(());
        }
    }

    // 统一输入态（PendingInput）：等待用户下一条消息完成输入。
    if !is_group {
        if let Some(user_id) = uid {
            if command_args(trimmed, "/cancel").is_some() {
                if let Some(input) = ctx.inputs.take(user_id) {
                    let ack = match input.kind {
                        InputKind::RechargeAmount => {
                            set_recharge_return_order(&ctx, user_id, None).await;
                            "已取消充值。"
                        }
                        InputKind::SubmitTarget => "已取消收录申请。",
                        InputKind::ReportTarget => "已取消举报。",
                        InputKind::WithdrawRequest => "已取消提现申请。",
                        InputKind::CloneBotToken => "已取消克隆机器人。",
                        InputKind::AdOrderDraft => {
                            clear_ad_order_draft(&ctx, user_id).await;
                            "已取消广告下单。"
                        }
                    };
                    if bot
                        .edit_message_text(msg.chat.id, MessageId(input.prompt_id), ack)
                        .await
                        .is_err()
                    {
                        bot.send_message(msg.chat.id, ack).await?;
                    }
                    return Ok(());
                }
                // 确认阶段已脱离 PendingInput；仍允许 /cancel 清理广告下单草稿。
                if load_ad_order_draft(&ctx, user_id).await.is_some() {
                    clear_ad_order_draft(&ctx, user_id).await;
                    bot.send_message(msg.chat.id, "已取消广告下单。").await?;
                    return Ok(());
                }
            }
            if !trimmed.starts_with('/') {
                if let Some(input) = ctx.inputs.get(user_id) {
                    if input.is_expired(INPUT_TTL) {
                        ctx.inputs.remove(user_id);
                        if input.kind == InputKind::AdOrderDraft {
                            clear_ad_order_draft(&ctx, user_id).await;
                        }
                    } else if input.chat_id == msg.chat.id.0 {
                        match input.kind {
                            InputKind::SubmitTarget => {
                                ctx.inputs.remove(user_id);
                                return submit_target_flow(&bot, &ctx, &msg, user_id, trimmed).await;
                            }
                            InputKind::ReportTarget => {
                                ctx.inputs.remove(user_id);
                                return report_flow(&bot, &ctx, &msg, user_id, trimmed).await;
                            }
                            InputKind::CloneBotToken => {
                                ctx.inputs.remove(user_id);
                                return clone_bot_flow(&bot, &ctx, &msg, user_id, trimmed).await;
                            }
                            InputKind::WithdrawRequest => {
                                ctx.inputs.remove(user_id);
                                return withdraw_flow(&bot, &ctx, &msg, user_id, trimmed).await;
                            }
                            InputKind::AdOrderDraft => {
                                return ad_order_flow(&bot, &ctx, &msg, user_id, trimmed).await;
                            }
                            InputKind::RechargeAmount => {
                                let prompt_id = input.prompt_id;
                                let is_reply = msg
                                    .reply_to_message()
                                    .map(|m| m.id.0 == prompt_id)
                                    .unwrap_or(false);
                                if parse_recharge_amount(trimmed).is_some() || is_reply {
                                    let Some(payment) = &ctx.payment else {
                                        ctx.inputs.remove(user_id);
                                        bot.send_message(msg.chat.id, "当前实例未配置在线支付。").await?;
                                        return Ok(());
                                    };
                                    let Some(cents) = parse_recharge_amount(trimmed) else {
                                        bot.send_message(
                                            msg.chat.id,
                                            "⚠️ 金额格式不正确，请输入数字，例如 <code>12.5</code>；发 /cancel 取消。",
                                        )
                                        .parse_mode(ParseMode::Html)
                                        .await?;
                                        return Ok(());
                                    };
                                    if cents < payment.settings().min_cents || cents > payment.settings().max_cents {
                                        bot.send_message(
                                            msg.chat.id,
                                            format!(
                                                "⚠️ 单笔充值金额需在 ${:.2} – ${:.2} 之间，请重新输入或发 /cancel 取消。",
                                                payment.settings().min_cents as f64 / 100.0,
                                                payment.settings().max_cents as f64 / 100.0
                                            ),
                                        )
                                        .parse_mode(ParseMode::Html)
                                        .await?;
                                        return Ok(());
                                    }
                                    ctx.inputs.remove(user_id);
                                    let return_order = take_recharge_return_order(&ctx, user_id).await;
                                    send_recharge_order(
                                        &bot,
                                        payment,
                                        msg.chat.id,
                                        user_id,
                                        cents,
                                        Some(MessageId(prompt_id)),
                                        return_order,
                                    )
                                    .await?;
                                    return Ok(());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Opportunistically index a public group's card while the bot is active in it, at most
    // once per GROUP_CARD_REFRESH per group (privacy-off bots see every message) and only
    // if the group allows it. The member count comes from the API, not a placeholder.
    if is_group {
        if let Some(uname) = msg.chat.username() {
            let due = ctx
                .group_card_seen
                .get(&msg.chat.id.0)
                .map(|t| t.elapsed() >= GROUP_CARD_REFRESH)
                .unwrap_or(true);
            if due {
                ctx.group_card_seen.insert(msg.chat.id.0, std::time::Instant::now());
                let allowed = ctx
                    .engine
                    .storage
                    .get_group_settings(msg.chat.id.0)
                    .await
                    .ok()
                    .flatten()
                    .map(|g| g.allow_public_index)
                    .unwrap_or(true);
                if allowed {
                    let members = bot.get_chat_member_count(msg.chat.id).await.unwrap_or(0);
                    // 主体规范 ID：与 Web 镜像 / MTProto 抓取同一派生规则，不按 Telegram 会话 ID 另建一条。
                    let peer_id = sousou_core::peer_identity::peer_id_for_username(uname);
                    let existing = ctx.engine.storage.get_peer(peer_id).await.ok().flatten();
                    let peer = if let Some(mut peer) = existing {
                        // 同一主体已由采集侧建立：只刷新活跃字段，不覆盖已有评级/状态。
                        peer.member_count = members.min(i32::MAX as u32) as i32;
                        if let Some(title) = msg.chat.title() {
                            peer.title = title.to_string();
                        }
                        peer.last_message_at = Some(Utc::now());
                        peer.updated_at = Utc::now();
                        peer
                    } else {
                        TgPeer {
                            id: peer_id,
                            username: Some(uname.to_ascii_lowercase()),
                            invite_hash: None,
                            peer_type: "group".to_string(),
                            title: msg.chat.title().unwrap_or(uname).to_string(),
                            about: String::new(),
                            member_count: members.min(i32::MAX as u32) as i32,
                            online_count: 0,
                            avg_views: 0.0,
                            active_posters_ratio: 0.1,
                            tgcred_score: 0.25,
                            impersonation_risk: false,
                            is_nsfw: false,
                            simhash: 0,
                            status: PEER_STATUS_INDEXED.to_string(),
                            // 未走初筛/收录流程：不预置评级（评级由收录管线决定）。
                            tier: String::new(),
                            tier_since: None,
                            quality_score: 0.5,
                            resident_account_id: None,
                            last_crawled_msg_id: msg.id.0,
                            last_message_at: Some(Utc::now()),
                            updated_at: Utc::now(),
                        }
                    };
                    let _ = ctx.engine.ingest_peer(peer).await;
                }
            }
        }
    }

    // ReplyKeyboardMarkup 按钮：Telegram 仅发送按钮文案（普通消息），这里用同一声明反查能力。
    if !is_group {
        if let Some(capability) = reply_keyboard_action(trimmed) {
            let user_id = uid.unwrap_or(0);
            let name = user_label(&msg);
            let page = match capability {
                "nav.start" => start_page(&ctx).await,
                "discover.categories" => render_discover_categories(&ctx, user_id, 0).await,
                "me.overview" => match try_render_tree_page(&ctx, user_id, &name, "me_overview").await {
                    Some(page) => page,
                    None => render_me_overview(&ctx, user_id, &name).await,
                },
                _ => start_page(&ctx).await,
            };
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page).await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .disable_link_preview(true)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
    }

    // Command Routing（按命令名匹配，兼容 /cmd@bot 形式）
    if let Some(args) = command_args(trimmed, "/start") {
        // Deep-link payload: t.me/<bot>?start=<payload> arrives as "/start <payload>".
        let payload = args.split_whitespace().next().unwrap_or("");
        if is_group {
            // "/start@bot add" after the user picked this group from a startgroup link;
            // onboarding itself happens in the my_chat_member handler.
            return Ok(());
        }

        if !payload.is_empty() {
            if let Ok(Some(token)) = ctx.engine.storage.get_traffic_token(payload).await {
                if token.is_usable(Utc::now()) {
                    let token_entry = EntryKind::from_code(&token.entry_kind)
                        .unwrap_or(EntryKind::DeepLink);
                    let start_actor = actor.clone().with_entry(
                        if matches!(token_entry, EntryKind::Legacy | EntryKind::AdminPreview) {
                            EntryKind::DeepLink
                        } else {
                            token_entry
                        },
                    );
                    let trace = TrafficRef::from_token(&token);
                    let placement = token
                        .meta
                        .get("placement")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let event = TrafficEvent::new(TRAFFIC_EVENT_BOT_START, &start_actor, &trace)
                        .with_attribution(AttributionLevel::Exact)
                        .with_surface("deep_link")
                        .with_target(&token.target_kind, token.target_ref.clone(), token.target_url.clone())
                        .with_placed(&placement, None)
                        .with_meta(serde_json::json!({ "purpose": token.purpose, "placement": placement }));
                    let _ = ctx.engine.storage.record_traffic_events(&[event]).await;

                    // 日报按钮：/start 同时记一次日报 click（真实用户 + 精确目标），与入队时的 served 形成漏斗。
                    if let Some(click) = sousou_core::digest::digest_click_event(
                        &token,
                        &start_actor,
                        &trace,
                        &placement,
                    ) {
                        let _ = ctx.engine.storage.record_traffic_events(&[click]).await;
                    }

                    match token.purpose_enum() {
                        Some(TrafficPurpose::SearchIntent) => {
                            let keyword = if !token.target_ref.trim().is_empty() {
                                token.target_ref.trim().to_string()
                            } else {
                                token
                                    .meta
                                    .get("keyword")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string()
                            };
                            if !keyword.is_empty() {
                                let search_actor = actor.clone().with_entry(EntryKind::DeepLink);
                                send_search(
                                    &bot,
                                    &ctx,
                                    &search_actor,
                                    Some(token.token.clone()),
                                    msg.chat.id,
                                    &keyword,
                                    &user_label(&msg),
                                    None,
                                )
                                .await?;
                                return Ok(());
                            }
                        }
                        Some(TrafficPurpose::Interpush)
                        | Some(TrafficPurpose::GroupJoin)
                        | Some(TrafficPurpose::DailyDigest) => {
                            let is_digest = token.purpose_enum() == Some(TrafficPurpose::DailyDigest);
                            let page = render_interpush_landing(&token);
                            let (text, kb) = crate::render_frame::page_parts_tracked(
                                &ctx,
                                &start_actor,
                                if is_digest { EntryKind::DeepLink } else { EntryKind::Interpush },
                                &trace,
                                page,
                            )
                            .await;
                            let _ = bot
                                .send_message(msg.chat.id, text)
                                .parse_mode(ParseMode::Html)
                                .disable_link_preview(true)
                                .reply_markup(kb)
                                .await;
                            let impression = TrafficEvent::new(
                                TRAFFIC_EVENT_IMPRESSION,
                                &start_actor,
                                &trace,
                            )
                            .with_attribution(AttributionLevel::Exact)
                            .with_surface(if is_digest { "daily_digest_landing" } else { "interpush_landing" })
                            .with_target(
                                if is_digest { token.target_kind.as_str() } else { "interpush" },
                                token.target_ref.clone(),
                                token.target_url.clone(),
                            );
                            let _ = ctx.engine.storage.record_traffic_events(&[impression]).await;
                            return Ok(());
                        }
                        Some(TrafficPurpose::GroupVerify) => {
                            match crate::group_modules::complete_group_verify(
                                &bot,
                                &ctx,
                                &token,
                                &start_actor,
                                "start",
                            )
                            .await
                            {
                                Ok(true) => {
                                    let _ = bot
                                        .send_message(msg.chat.id, "✅ 验证成功，已解除群内限制。")
                                        .await;
                                }
                                Ok(false) => {
                                    let _ = bot
                                        .send_message(
                                            msg.chat.id,
                                            "请确认你已加入目标群组/频道后再点击验证。",
                                        )
                                        .await;
                                }
                                Err(e) => warn!("group verify failed: {e}"),
                            }
                            return Ok(());
                        }
                        Some(TrafficPurpose::Referral) => {
                            if let Some(invitee_uid) = start_actor.tg_user_id {
                                if let Ok(inviter_uid) = token.target_ref.trim().parse::<i64>() {
                                    match attribute_referral(
                                        ctx.engine.storage.as_ref(),
                                        invitee_uid,
                                        inviter_uid,
                                        &ctx.endpoint.username,
                                    )
                                    .await
                                    {
                                        Ok(true) => info!(
                                            invitee = invitee_uid,
                                            inviter = inviter_uid,
                                            "referral attributed"
                                        ),
                                        Ok(false) => {}
                                        Err(e) => warn!("referral attribution failed: {e}"),
                                    }
                                }
                            }
                        }
                        Some(TrafficPurpose::CloneBot) => {
                            let target_ok = token.target_ref.trim().is_empty()
                                || token
                                    .target_ref
                                    .trim()
                                    .trim_start_matches('@')
                                    .eq_ignore_ascii_case(
                                        ctx.endpoint.username.trim().trim_start_matches('@'),
                                    );
                            if ctx.owner_tg_uid.is_none() && target_ok {
                                let uid_value = uid.unwrap_or(0);
                                let name = user_label(&msg);
                                let page = match try_render_tree_page(
                                    &ctx,
                                    uid_value,
                                    &name,
                                    crate::sub_bot::CLONE_BOT_PAGE,
                                )
                                .await
                                {
                                    Some(v) => v,
                                    None => crate::pages::render_me_clone_bot(&ctx),
                                };
                                let (text, kb) = crate::render_frame::page_parts_tracked(
                                    &ctx,
                                    &start_actor,
                                    start_actor.entry_kind,
                                    &trace,
                                    page,
                                )
                                .await;
                                bot.send_message(msg.chat.id, text)
                                    .parse_mode(ParseMode::Html)
                                    .disable_link_preview(true)
                                    .reply_markup(kb)
                                    .await?;
                                return Ok(());
                            }
                        }
                        _ => {}
                    }

                    let page = start_page(&ctx).await;
                    let (welcome, kb) = crate::render_frame::page_parts_tracked(
                        &ctx,
                        &start_actor,
                        start_actor.entry_kind,
                        &trace,
                        page,
                    )
                    .await;
                    bot.send_message(msg.chat.id, welcome)
                        .parse_mode(ParseMode::Html)
                        .reply_markup(kb)
                        .await?;
                    let hint = crate::menu::start_hint_text(&ctx).await;
                    let _ = bot
                        .send_message(msg.chat.id, hint)
                        .reply_markup(reply_keyboard_markup())
                        .await;
                    return Ok(());
                }
            }
        }

        // 旧深链迁移读取窗口（只读，不再签发）：q_ / a_。
        if let Some(qt) = payload.strip_prefix("q_") {
            if let Some(query) = ctx.engine.storage.get_query_token(qt).await.ok().flatten() {
                let deep_actor = actor.clone().with_entry(EntryKind::DeepLink);
                send_search(
                    &bot,
                    &ctx,
                    &deep_actor,
                    None,
                    msg.chat.id,
                    &query,
                    &user_label(&msg),
                    None,
                )
                .await?;
                return Ok(());
            }
        }
        if let (Some(invitee_uid), Some(inviter_uid)) = (uid, parse_start_referral(payload)) {
            match attribute_referral(
                ctx.engine.storage.as_ref(),
                invitee_uid,
                inviter_uid,
                &ctx.endpoint.username,
            )
            .await
            {
                Ok(true) => info!(
                    invitee = invitee_uid,
                    inviter = inviter_uid,
                    "referral attributed"
                ),
                Ok(false) => {}
                Err(e) => warn!("referral attribution failed: {e}"),
            }
        }

        let home_page = start_page(&ctx).await;
        let (welcome, kb) = crate::render_frame::page_parts_tracked(
            &ctx,
            &actor,
            actor.entry_kind,
            &TrafficRef::default(),
            home_page,
        )
        .await;
        bot.send_message(msg.chat.id, welcome)
            .parse_mode(ParseMode::Html)
            .reply_markup(kb)
            .await?;
        // SOSO 同款第二条提示消息：携带 ReplyKeyboardMarkup（首页 / 发现 / 我的）与输入框占位符。
        let hint = crate::menu::start_hint_text(&ctx).await;
        let _ = bot
            .send_message(msg.chat.id, hint)
            .reply_markup(reply_keyboard_markup())
            .await;
        return Ok(());
    }

    // SOSO /help：进入可编排的「帮助」树节点（与菜单按钮同一页面）。
    if command_args(trimmed, "/help").is_some() {
        if !is_group {
            if let Some(user_id) = uid {
                let name = user_label(&msg);
                let page = match try_render_tree_page(&ctx, user_id, &name, "help").await {
                    Some(page) => page,
                    None => render_help_home(&ctx).await,
                };
                let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page).await;
                bot.send_message(msg.chat.id, text)
                    .parse_mode(ParseMode::Html)
                    .reply_markup(kb)
                    .await?;
            }
        }
        return Ok(());
    }

    // SOSO 私聊快捷命令：只做能力入口，不承载业务实现。
    if !is_group {
        if command_args(trimmed, "/hotkeys").is_some() {
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), render_hot_page(&ctx, HotWindow::DEFAULT).await).await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
        if command_args(trimmed, "/rank").is_some() {
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), render_rank_overview(&ctx).await).await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
        if command_args(trimmed, "/invite").is_some() {
            let Some(user_id) = uid else {
                return Ok(());
            };
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), render_me_invite(&ctx, user_id, "a:nav.start").await).await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
    }

    if let Some(arg) = command_args(trimmed, "/report") {
        let body = arg.trim();
        if body.is_empty() {
            if is_group {
                bot.send_message(msg.chat.id, "🚨 用法：<code>/report @违规频道名 举报原因</code>")
                    .parse_mode(ParseMode::Html)
                    .await?;
            } else if let Some(user_id) = uid {
                ctx.inputs.prune(INPUT_TTL);
                ctx.inputs.set(
                    user_id,
                    PendingInput::new(InputKind::ReportTarget, msg.chat.id.0, msg.id.0),
                );
                bot.send_message(
                    msg.chat.id,
                    "🚨 请直接发送举报内容：<code>@违规频道名 举报原因</code>；发 /cancel 取消。",
                )
                .parse_mode(ParseMode::Html)
                .await?;
            }
            return Ok(());
        }
        if let Some(user_id) = uid {
            return report_flow(&bot, &ctx, &msg, user_id, body).await;
        }
        return Ok(());
    }
    if let Some(arg) = command_args(trimmed, "/submit") {
        let target_str = arg.trim();
        if target_str.is_empty() {
            if is_group {
                return submit_target_flow(&bot, &ctx, &msg, uid.unwrap_or(0), "").await;
            }
            if let Some(user_id) = uid {
                ctx.inputs.prune(INPUT_TTL);
                ctx.inputs.set(
                    user_id,
                    PendingInput::new(InputKind::SubmitTarget, msg.chat.id.0, msg.id.0),
                );
                bot.send_message(
                    msg.chat.id,
                    "📥 请直接发送要收录的群组/频道 <code>@username</code> 或 <code>https://t.me/...</code>；发 /cancel 取消。",
                )
                .parse_mode(ParseMode::Html)
                .await?;
            }
            return Ok(());
        }
        return submit_target_flow(&bot, &ctx, &msg, uid.unwrap_or(0), target_str).await;
    }
    if let Some(arg) = command_args(trimmed, "/recharge") {
        let Some(user_id) = uid else {
            return Ok(());
        };
        if is_group {
            bot.send_message(msg.chat.id, "🔒 请私聊机器人发送 /recharge 充值推广金。")
                .await?;
            return Ok(());
        }
        let Some(payment) = &ctx.payment else {
            bot.send_message(msg.chat.id, "⚠️ 当前实例未配置在线支付，请联系管理员手动充值。")
                .await?;
            return Ok(());
        };
        let min_usdt = payment.settings().min_cents as f64 / 100.0;
        let max_usdt = payment.settings().max_cents as f64 / 100.0;
        let arg = arg.trim();
        if arg.is_empty() {
            bot.send_message(
                msg.chat.id,
                format!(
                    "💳 <b>推广金充值</b>\n<code>/recharge 金额USDT</code>\n例：<code>/recharge 10</code>\n\n• 支持 {} / {}\n• 单笔 ${:.2} – ${:.2}\n• 支付成功后自动到账，可在「我的」菜单查看余额",
                    payment.provider().token().to_uppercase(),
                    payment.provider().network(),
                    min_usdt,
                    max_usdt
                ),
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        }
        let Some(cents) = parse_recharge_amount(arg) else {
            bot.send_message(
                msg.chat.id,
                "⚠️ 金额格式不正确，请发送如 <code>/recharge 12.5</code> 或 <code>/recharge 20 USDT</code>。",
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        };
        if cents < payment.settings().min_cents || cents > payment.settings().max_cents {
            bot.send_message(
                msg.chat.id,
                format!(
                    "⚠️ 单笔充值金额需在 ${:.2} – ${:.2} 之间。",
                    min_usdt, max_usdt
                ),
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        }
        send_recharge_order(&bot, payment, msg.chat.id, user_id, cents, None, None).await?;
        return Ok(());
    }

    if command_args(trimmed, "/config").is_some() && is_group {
        let Some(user_id) = uid else {
            return Ok(());
        };
        if !is_chat_admin(&bot, msg.chat.id, user_id).await {
            bot.send_message(msg.chat.id, "🔒 只有群主或管理员可以修改本群设置。")
                .reply_parameters(ReplyParameters::new(msg.id))
                .await?;
            return Ok(());
        }
        let current = ensure_group_settings(&bot, &ctx, &msg.chat, Some(user_id)).await;
        let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), render_group_config_page(&ctx, &current)).await;
        bot.send_message(msg.chat.id, text)
            .parse_mode(ParseMode::Html)
            .reply_markup(kb)
            .await?;
        return Ok(());
    }

    if command_args(trimmed, "/verify").is_some() {
        bot.send_message(msg.chat.id, "请回到群内点击「我不是机器人」验证按钮完成验证。").await?;
        return Ok(());
    }
    if command_args(trimmed, "/mygroup").is_some() && is_group {
        let Some(user_id) = uid else {
            return Ok(());
        };
        let text = match ctx.engine.storage.get_group_settings(msg.chat.id.0).await.ok().flatten() {
            Some(gs) => format!(
                "👥 <b>{}</b>\n群内搜索：{}\n触发方式：{}\n关键词上限：{} 单位\n限速：{} / {} 次/分",
                html_escape(&gs.chat_title),
                if gs.search_enabled { "开启" } else { "关闭" },
                if gs.trigger_mode == "all" { "所有消息" } else { "前缀" },
                gs.search_max_units,
                gs.search_rate_per_user_min,
                gs.search_rate_per_chat_min
            ),
            None => "本群尚未配置群管设置。".to_string(),
        };
        if bot
            .send_message(ChatId(user_id), text)
            .parse_mode(ParseMode::Html)
            .await
            .is_err()
        {
            bot.send_message(msg.chat.id, format!("👥 {} 的群资料已私聊发送。", msg.chat.title().unwrap_or("本群"))).await?;
        }
        return Ok(());
    }
    if is_group {
        if let Some(user_id) = uid {
            if handle_group_admin_command(&bot, &ctx, &msg, user_id).await? {
                return Ok(());
            }
        }
    }

    // 斜杠命令统一兜底：已登记的 Planned 能力统一渲染 planned_page（不再各自写“即将上线”），
    // 未识别的命令不再落入搜索；旧 maotan 命令已从注册表删除。
    if trimmed.starts_with('/') && group_search_cmd.is_none() {
        let name = command_head(trimmed).trim_start_matches('/').to_ascii_lowercase();
        if name == "cancel" {
            if !is_group {
                bot.send_message(msg.chat.id, "当前没有可取消的操作。").await?;
            }
            return Ok(());
        }
        if name == "key" && !is_group {
            let arg = command_args(trimmed, "/key").unwrap_or("").trim().to_string();
            let page = if arg.is_empty() {
                render_keyword_ad_home(&ctx).await
            } else {
                render_keyword_rank_page(&ctx, uid.unwrap_or(0), &arg).await
            };
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page).await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .disable_link_preview(true)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
        if let Some(spec) = crate::commands::find(&name) {
            if let Some(page) = crate::capabilities::planned_page(spec.capability) {
                let allowed = if is_group && spec.scope == crate::commands::CommandScope::GroupAdmin {
                    match uid {
                        Some(u) => is_chat_admin(&bot, msg.chat.id, u).await,
                        None => false,
                    }
                } else {
                    true
                };
                if allowed && spec.published {
                    let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page).await;
                    bot.send_message(msg.chat.id, text)
                        .parse_mode(ParseMode::Html)
                        .reply_markup(kb)
                        .await?;
                }
            } else if !is_group && spec.published && spec.capability == "help.home" && name == "help" {
                // /help 已在上方分支处理。
            } else if !is_group && spec.published {
                // Ready 能力但无独立命令分支：回到对应菜单入口。
                let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), start_page(&ctx).await).await;
                bot.send_message(msg.chat.id, text)
                    .parse_mode(ParseMode::Html)
                    .reply_markup(kb)
                    .await?;
            }
        } else if !is_group {
            bot.send_message(
                msg.chat.id,
                "未识别的命令，发送 /start 查看菜单或直接发送关键词搜索。",
            )
            .await?;
        }
        return Ok(());
    }

    // Group trigger filtering + anti-flood auto-delete scheduling
    let mut query_text = trimmed.to_string();
    let mut auto_delete_secs = 0u32;

    if is_group {
        let gset = ctx
            .engine
            .storage
            .get_group_settings(msg.chat.id.0)
            .await
            .ok()
            .flatten();
        let mode = gset
            .as_ref()
            .map(|g| g.trigger_mode.as_str())
            .unwrap_or("prefix");
        auto_delete_secs = gset.as_ref().map(|g| g.auto_delete_secs).unwrap_or(60);
        if gset.as_ref().is_some_and(|g| !g.search_enabled) {
            return Ok(());
        }

        if let Some(q) = group_search_cmd {
            query_text = q;
        } else if mode == "off" {
            return Ok(());
        } else if mode == "prefix" {
            let matched = ctx
                .group_prefixes
                .iter()
                .find_map(|p| trimmed.strip_prefix(p));
            let Some(stripped) = matched else {
                return Ok(());
            };
            query_text = stripped.trim().to_string();
            if query_text.is_empty() {
                return Ok(());
            }
        }
    }

    let group = is_group.then_some((msg.chat.id.0, msg.id, auto_delete_secs));
    send_search(&bot, &ctx, &actor, None, msg.chat.id, &query_text, &user_label(&msg), group).await?;
    Ok(())
}
