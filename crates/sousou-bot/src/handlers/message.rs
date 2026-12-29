//! 消息处理：搜索、命令、私聊流程与群管入口。
use super::*;
use super::message_group::{group_search_allowed, refresh_group_card};
use super::message_profile::{get_user_ban_cached, maybe_write_user_profile};

pub(super) async fn handle_message(
    bot: TgBot,
    msg: Message,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx).await;
    // 用户克隆 BOT 工作中第一步：校验名称/签名/描述，违规立即停用并通知受益人。
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let is_group = msg.chat.is_group() || msg.chat.is_supergroup();
    // 用户展示资料缓存（昵称 / @username）：每条消息顺手刷新（见 `maybe_write_user_profile`）；身份仍是 tg_user_id。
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
        // 用户展示资料缓存（昵称 / @username）：每条消息顺手刷新，但相同内容
        // 在 60s 窗口内只写一次库（见 `maybe_write_user_profile`）。身份仍是 tg_user_id。
        let _ = maybe_write_user_profile(
            ctx.engine.storage.as_ref(),
            u.id.0 as i64,
            u.username.as_deref().unwrap_or_default(),
            &nickname,
        );
    }
    let actor = crate::render_frame::actor_from_message(
        &msg,
        &ctx,
        if is_group { EntryKind::OwnSearchGroup } else { EntryKind::BotPrivate },
    );
    // 封禁拦截：Bot 入口统一闸门（与 MiniApp / 后台共用 user_bans）。
    // 30s 本地缓存见 `get_user_ban_cached`：封禁/解封到本入口生效最多 30s 窗口。
    if let Some(uid) = msg.from.as_ref().map(|u| u.id.0 as i64).filter(|u| *u > 0) {
        if let Ok(Some(ban)) = get_user_ban_cached(ctx.engine.storage.as_ref(), uid).await {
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

    let group_search_cmd = is_group && crate::commands::is_group_search_command(trimmed);

    // 群内搜索门禁（/s /so 命令与普通消息共用同一套门禁），细节见 `message_group`。
    if is_group && (!trimmed.starts_with('/') || group_search_cmd) {
        let Some(uid_value) = uid else {
            return Ok(());
        };
        if !group_search_allowed(&bot, &ctx, &msg, trimmed, group_search_cmd, uid_value).await {
            return Ok(());
        }
    }

    // 新引擎：若该用户有一条 active 的 flow 会话正停在 Ask/Choose，这条消息就是输入。
    if !trimmed.starts_with('/') {
        if let Some(user_id) = uid {
            if crate::handlers::flow_runtime::try_advance_with_input(
                &bot, &ctx, &msg, user_id, trimmed,
            )
            .await?
            {
                return Ok(());
            }
        }
    }

    // 统一输入态（ActionPrompt）：等待用户下一条消息完成输入。
    if !is_group {
        if let Some(user_id) = uid {
            if !trimmed.starts_with('/')
                && crate::handlers::action_runtime::try_handle_pending_input(
                    &bot, &ctx, &msg, user_id, trimmed,
                )
                .await?
            {
                return Ok(());
            }
        }
    }
    // 公开群卡片顺手刷新（每群最多每 GROUP_CARD_REFRESH 一次），细节见 `message_group`。
    if is_group {
        refresh_group_card(&bot, &ctx, &msg).await;
    }

    // /start payload hook: keep deep-link/referral/group-verify handling only;
    // plain /start falls through to the single command dispatcher below.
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
                    crate::features::search::service::record_event(ctx.engine.storage.as_ref(), &event).await;

                    // 日报按钮：/start 同时记一次日报 click（真实用户 + 精确目标），与入队时的 served 形成漏斗。
                    if let Some(click) = sousou_core::digest::digest_click_event(
                        &token,
                        &start_actor,
                        &trace,
                        &placement,
                    ) {
                        crate::features::search::service::record_event(ctx.engine.storage.as_ref(), &click).await;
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
                                send_search(SendSearchRequest {
                                    bot: &bot,
                                    ctx: &ctx,
                                    actor: &search_actor,
                                    initial_token: Some(token.token.clone()),
                                    chat_id: msg.chat.id,
                                    query_text: &keyword,
                                    user_name: &user_label(&msg),
                                    group: None,
                                })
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
                            crate::features::search::service::record_event(ctx.engine.storage.as_ref(), &impression).await;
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
                                let page = crate::menu::render_menu_page(
                                    &ctx, uid.unwrap_or(0), &user_label(&msg), "clone.bot", None,
                                ).await.unwrap_or_else(|| PageView::new("", "克隆机器人页面暂不可用"));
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

                    let page = start_page_for(&ctx, uid.unwrap_or(0)).await;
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
                    if !hint.trim().is_empty() {
                        let _ = bot.send_message(msg.chat.id, hint).await;
                    }
                    return Ok(());
                }
            }
        }

        if !payload.is_empty() {
        // 旧深链迁移读取窗口（只读，不再签发）：q_ / a_。
        if let Some(qt) = payload.strip_prefix("q_") {
            if let Some(query) = ctx.engine.storage.get_query_token(qt).await.ok().flatten() {
                let deep_actor = actor.clone().with_entry(EntryKind::DeepLink);
                send_search(SendSearchRequest {
                    bot: &bot,
                    ctx: &ctx,
                    actor: &deep_actor,
                    initial_token: None,
                    chat_id: msg.chat.id,
                    query_text: &query,
                    user_name: &user_label(&msg),
                    group: None,
                })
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

        }
    }

    if trimmed.starts_with('/') {
        let name = command_head(trimmed).trim_start_matches('/').to_ascii_lowercase();
        // 裸 `/start`：走启动编排（§5.1 / §6 约束 16）。带 payload 的深链在上面
        // 已被各自的逻辑吃掉，能走到这里的就是裸 `/start`（或空 payload）。
        if name == "start" && !is_group {
            if let Some(user_id) = uid {
                let payload = command_args(trimmed, "/start").unwrap_or("");
                if crate::entry::bare_start_uses_start_flow(Some(payload)) {
                    if crate::handlers::flow_runtime::run_start_flow(&bot, &ctx, &msg, user_id).await? {
                        return Ok(());
                    }
                }
            }
        }
        // 新引擎（docs/command-subject-contract.md §11 步骤 6 前的地基）：
        // 注册表能查到的命令先交给 flow 引擎；查不到再回落到旧分发。
        if let Some(user_id) = uid {
            if crate::handlers::flow_runtime::try_handle_command(&bot, &ctx, &msg, user_id, &name).await? {
                return Ok(());
            }
        }
        let spec = if is_group {
            crate::commands::find_for_scope(&name, crate::commands::CommandScope::GroupAdmin)
                .or_else(|| crate::commands::find_for_scope(&name, crate::commands::CommandScope::GroupMember))
        } else {
            crate::commands::find_for_scope(&name, crate::commands::CommandScope::Private)
        };
        let Some(spec) = spec else {
            if !is_group {
                bot.send_message(msg.chat.id, "未识别的命令，发送 /start 查看菜单或直接发送关键词搜索。").await?;
            }
            return Ok(());
        };
        if is_group && spec.spec.admin_only {
            let allowed = match uid {
                Some(u) => is_chat_admin(&bot, msg.chat.id, u).await,
                None => false,
            };
            if !allowed {
                bot.send_message(msg.chat.id, "🔒 只有群主或管理员可以使用该命令。").await?;
                return Ok(());
            }
        }
        match spec.target() {
            sousou_core::action::EntryTarget::Page { page_id } => {
                let page = crate::menu::render_menu_page_in_chat(
                    &ctx, uid.unwrap_or(0), &user_label(&msg), page_id.as_str(),
                    Some(msg.chat.id.0), &std::collections::BTreeMap::new(),
                ).await.unwrap_or_else(|| PageView::new("", "该命令还没有配置页面。"));
                let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page).await;
                bot.send_message(msg.chat.id, text)
                    .parse_mode(ParseMode::Html)
                    .reply_markup(kb)
                    .await?;
                if name == "start" && !is_group {
                    let hint = crate::menu::start_hint_text(&ctx).await;
                    if !hint.trim().is_empty() {
                        bot.send_message(msg.chat.id, hint).await?;
                    }
                }
            }
            sousou_core::action::EntryTarget::Action { action_id } => {
                let Some(user_id) = uid else { return Ok(()); };
                let args = command_args(trimmed, &format!("/{name}")).unwrap_or("");
                let input = crate::actions::ActionInput::empty().with("command_args", args.to_string());
                crate::handlers::action_runtime::execute_action_message(
                    crate::handlers::action_runtime::ActionMessageInvocation {
                        bot: &bot, ctx: &ctx, msg: &msg, uid: user_id, display_name: &user_label(&msg),
                        action_id: action_id.as_str(), input, edit_prompt_id: None,
                    },
                ).await?;
            }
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

        if mode == "off" {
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
    send_search(SendSearchRequest {
        bot: &bot, ctx: &ctx, actor: &actor, initial_token: None, chat_id: msg.chat.id,
        query_text: &query_text, user_name: &user_label(&msg), group,
    }).await?;
    Ok(())
}
