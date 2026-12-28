//! 采集与成员权限事件模块：频道新帖、编辑帖、Bot 管理员状态与入群事件。
//! 从 handlers.rs 按采集/成员事件用例纵切。

use super::*;

pub(super) async fn handle_channel_post(
    bot: TgBot,
    msg: Message,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    use crate::page_view::PageViewTelegramExt;
    let ctx = live_ctx(ctx).await;
    if !msg.chat.is_channel() {
        return Ok(());
    }
    let _ = crate::collector::archive_incoming_message(&ctx, &msg).await;
    if msg.edit_date().is_some() {
        return Ok(());
    }
    let Some(text) = msg.text() else { return Ok(()); };
    let trimmed = text.trim();
    if !trimmed.starts_with('/') {
        return Ok(());
    }
    let name = command_head(trimmed).trim_start_matches('/').to_ascii_lowercase();
    let Some(spec) = crate::commands::find_for_scope(&name, crate::commands::CommandScope::Channel) else {
        return Ok(());
    };
    match spec.target() {
        sousou_core::action::EntryTarget::Page { page_id } => {
            let Some(page) = crate::menu::render_menu_page_in_chat(
                &ctx, 0, "", page_id.as_str(), Some(msg.chat.id.0), &std::collections::BTreeMap::new(),
            ).await else {
                return Ok(());
            };
            let Ok((text, kb)) = page.into_telegram() else { return Ok(()); };
            let _ = bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await;
        }
        sousou_core::action::EntryTarget::Action { .. } => {}
    }
    Ok(())
}

/// 群消息编辑：只做增量归档（同 doc_id upsert），不触发搜索 / 命令逻辑。
pub(super) async fn handle_edited_message(
    _bot: TgBot,
    msg: Message,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx).await;
    if msg.chat.is_group() || msg.chat.is_supergroup() {
        let _ = crate::collector::archive_incoming_message(&ctx, &msg).await;
    }
    Ok(())
}

/// 增量监听停止通知（统一通知层：bot_jobs + notify_templates）。
async fn notify_collector_stopped(ctx: &BotRuntimeContext, gs: &GroupSettings, reason: &str) {
    if gs.owner_tg_uid <= 0 {
        return;
    }
    let title = if gs.chat_title.trim().is_empty() {
        gs.chat_username
            .clone()
            .unwrap_or_else(|| format!("#{}", gs.chat_id))
    } else {
        gs.chat_title.clone()
    };
    crate::jobs::enqueue_notify(
        ctx.engine.storage.as_ref(),
        &ctx.endpoint.username,
        gs.owner_tg_uid,
        "collector_stopped",
        serde_json::json!({ "频道名": title, "原因": reason }),
        &format!("collector_stopped:{}:{}", gs.chat_id, Utc::now().timestamp()),
        None,
    )
    .await;
}

/// Fires when the bot itself is added to or removed from a chat.
pub(super) async fn handle_my_chat_member(
    bot: TgBot,
    upd: ChatMemberUpdated,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx).await;
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let chat = &upd.chat;
    let is_channel = chat.is_channel();
    if !(chat.is_group() || chat.is_supergroup() || is_channel) {
        return Ok(());
    }
    let joined = upd.new_chat_member.is_present() && !upd.old_chat_member.is_present();
    let left = !upd.new_chat_member.is_present() && upd.old_chat_member.is_present();
    // Telegram also sends my_chat_member when the bot is promoted/demoted; keep admin state,
    // permission snapshot and SubjectCollector state in sync.
    let bot_admin = upd.new_chat_member.is_present() && upd.new_chat_member.is_privileged();
    let perms = crate::collector::permission_snapshot(&upd.new_chat_member);
    let verified_at = Some(chrono::Utc::now());
    if left {
        if let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(chat.id.0).await {
            let was_admin = gs.bot_is_admin;
            gs.trigger_mode = "off".to_string();
            gs.bot_is_admin = false;
            gs.collector_state = sousou_core::collector::collector_state_after_membership(
                &gs.collector_state,
                was_admin,
                true,
                false,
                false,
            )
            .to_string();
            gs.bot_permissions = perms;
            gs.collector_verified_at = verified_at;
            let _ = crate::features::group::save_group_settings(ctx.engine.storage.as_ref(), &gs).await;
            if was_admin {
                notify_collector_stopped(&ctx, &gs, "机器人已被移出群组/频道").await;
            }
        }
        info!("@{} was removed from group {}", ctx.endpoint.username, chat.id.0);
        return Ok(());
    }
    let adder = upd.from.id.0 as i64;
    if joined {
        let actor = ActorContext {
            tg_user_id: Some(adder),
            identity_source: IdentitySource::ChatMemberUpdate,
            bot_id: ctx.bot_id,
            bot_username: ctx.endpoint.username.clone(),
            chat_id: Some(chat.id.0),
            chat_type: if is_channel {
                ChatKind::Channel
            } else if chat.is_supergroup() {
                ChatKind::Supergroup
            } else {
                ChatKind::Group
            },
            entry_kind: EntryKind::GroupModule,
            display_name: upd.from.full_name(),
        };
        let mut event = TrafficEvent::new(TRAFFIC_EVENT_BOT_ADDED, &actor, &TrafficRef::default())
            .with_attribution(AttributionLevel::Direct)
            .with_surface("my_chat_member")
            .with_target("chat", chat.id.0.to_string(), "")
            .with_meta(serde_json::json!({
                "chat_title": chat.title().unwrap_or(""),
                "bot_username": ctx.endpoint.username,
            }));
        event.source_chat_id = Some(chat.id.0);
        event.source_group_id = Some(chat.id.0);
        crate::features::search::service::record_event(ctx.engine.storage.as_ref(), &event).await;
    }
    let adder_is_admin = is_chat_admin(&bot, chat.id, adder).await;
    let mut gs = ensure_group_settings(&bot, &ctx, chat, adder_is_admin.then_some(adder)).await;
    let was_admin = gs.bot_is_admin;
    let full_collected = match gs.chat_username.as_deref() {
        Some(uname) if !uname.trim().is_empty() => ctx
            .engine
            .storage
            .find_peer_by_username(uname)
            .await
            .ok()
            .flatten()
            .is_some_and(|p| p.is_full_collected()),
        _ => false,
    };
    let new_state = sousou_core::collector::collector_state_after_membership(
        &gs.collector_state,
        was_admin,
        false,
        bot_admin,
        full_collected,
    )
    .to_string();
    let perms_changed = gs.bot_permissions != perms;
    if gs.bot_is_admin != bot_admin
        || gs.collector_state != new_state
        || perms_changed
        || gs.collector_verified_at.is_none()
    {
        gs.bot_is_admin = bot_admin;
        gs.collector_state = new_state;
        gs.bot_permissions = perms;
        gs.collector_verified_at = verified_at;
        let _ = crate::features::group::save_group_settings(ctx.engine.storage.as_ref(), &gs).await;
    }
    if was_admin && !bot_admin {
        notify_collector_stopped(&ctx, &gs, "机器人被取消管理员权限").await;
    }
    if !joined {
        return Ok(());
    }
    if is_channel {
        // 频道只记录归属（供 Miniapp「我的群频道」与后台使用），不发送群欢迎语。
        info!("@{} joined channel {} (owner {})", ctx.endpoint.username, chat.id.0, gs.owner_tg_uid);
        return Ok(());
    }
    if gs.trigger_mode == "off" {
        gs.trigger_mode = "prefix".to_string();
        let _ = crate::features::group::save_group_settings(ctx.engine.storage.as_ref(), &gs).await;
    }
    info!("@{} joined group {} (owner {})", ctx.endpoint.username, chat.id.0, gs.owner_tg_uid);
    let prefixes = ctx.group_prefixes.iter().map(|p| p.trim()).collect::<Vec<_>>().join(" / ");
    let owner_line = if gs.owner_tg_uid != 0 {
        "搜索分成自动记到群主账户，群主可在「我的」菜单查看。".to_string()
    } else {
        "群主或管理员发 /config 即可开启搜索分成。".to_string()
    };
    bot.send_message(
        chat.id,
        format!(
            "👋 {}已加入本群！\n群成员发送「{prefixes} 关键词」即可搜索，结果 {} 秒后自动清理，不刷屏。\n{owner_line}",
            ctx.brand.name,
            gs.auto_delete_secs
        ),
    )
    .disable_notification(true)
    .await?;
    Ok(())
}

/// 群/频道成员状态变化：只在 Bot 有管理员权限时由 Telegram 推送；记录精确 joined/left。
pub(super) async fn handle_chat_member(
    bot: TgBot,
    upd: ChatMemberUpdated,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx).await;
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let chat = &upd.chat;
    if !(chat.is_group() || chat.is_supergroup() || chat.is_channel()) {
        return Ok(());
    }
    let user = &upd.new_chat_member.user;
    if user.is_bot {
        return Ok(());
    }
    let joined = upd.new_chat_member.is_present() && !upd.old_chat_member.is_present();
    let left = !upd.new_chat_member.is_present() && upd.old_chat_member.is_present();
    if !joined && !left {
        return Ok(());
    }
    let uid = user.id.0 as i64;
    let actor = ActorContext {
        tg_user_id: Some(uid),
        identity_source: IdentitySource::ChatMemberUpdate,
        bot_id: ctx.bot_id,
        bot_username: ctx.endpoint.username.clone(),
        chat_id: Some(chat.id.0),
        chat_type: if chat.is_channel() {
            ChatKind::Channel
        } else if chat.is_supergroup() {
            ChatKind::Supergroup
        } else {
            ChatKind::Group
        },
        entry_kind: EntryKind::GroupModule,
        display_name: user.full_name(),
    };
    let mut trace = TrafficRef::default();
    let mut meta = serde_json::json!({
        "via_join_request": upd.via_join_request,
        "via_chat_folder_invite_link": upd.via_chat_folder_invite_link,
    });
    if let Some(link) = &upd.invite_link {
        meta["invite_link"] = serde_json::json!(link.invite_link);
        if let Some(name) = &link.name {
            meta["invite_name"] = serde_json::json!(name);
        }
        if let Ok(Some(token)) = ctx
            .engine
            .storage
            .find_traffic_token_by_target("group_join", &link.invite_link)
            .await
        {
            trace = TrafficRef::from_token(&token);
        }
    }
    let event_type = if joined {
        TRAFFIC_EVENT_JOINED
    } else {
        TRAFFIC_EVENT_LEFT
    };
    let mut event = TrafficEvent::new(event_type, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface("chat_member")
        .with_target("chat", chat.id.0.to_string(), "")
        .with_meta(meta)
        .with_dedupe(format!(
            "member:{event_type}:{}:{}:{}",
            chat.id.0,
            uid,
            upd.date.timestamp()
        ));
    event.source_chat_id = Some(chat.id.0);
    event.source_group_id = Some(chat.id.0);
    crate::features::search::service::record_event(ctx.engine.storage.as_ref(), &event).await;
    Ok(())
}

/// 入群申请：记录精确 join_request；若 group_security:<chat_id>.auto_approve_join = true 则自动批准。
pub(super) async fn handle_chat_join_request(
    bot: TgBot,
    req: teloxide::types::ChatJoinRequest,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx).await;
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let chat = &req.chat;
    if !(chat.is_group() || chat.is_supergroup() || chat.is_channel()) || req.from.is_bot {
        return Ok(());
    }
    let actor = ActorContext {
        tg_user_id: Some(req.from.id.0 as i64),
        identity_source: IdentitySource::ChatJoinRequest,
        bot_id: ctx.bot_id,
        bot_username: ctx.endpoint.username.clone(),
        chat_id: Some(chat.id.0),
        chat_type: if chat.is_channel() {
            ChatKind::Channel
        } else if chat.is_supergroup() {
            ChatKind::Supergroup
        } else {
            ChatKind::Group
        },
        entry_kind: EntryKind::GroupModule,
        display_name: req.from.full_name(),
    };
    let mut trace = TrafficRef::default();
    let mut meta = serde_json::json!({ "bio": req.bio });
    if let Some(link) = &req.invite_link {
        meta["invite_link"] = serde_json::json!(link.invite_link);
        if let Some(name) = &link.name {
            meta["invite_name"] = serde_json::json!(name);
        }
        if let Ok(Some(token)) = ctx
            .engine
            .storage
            .find_traffic_token_by_target("group_join", &link.invite_link)
            .await
        {
            trace = TrafficRef::from_token(&token);
        }
    }
    let mut event = TrafficEvent::new(TRAFFIC_EVENT_JOIN_REQUEST, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface("chat_join_request")
        .with_target("chat", chat.id.0.to_string(), "")
        .with_meta(meta)
        .with_dedupe(format!(
            "join_request:{}:{}:{}",
            chat.id.0,
            req.from.id.0,
            req.date.timestamp()
        ));
    event.source_chat_id = Some(chat.id.0);
    event.source_group_id = Some(chat.id.0);
    crate::features::search::service::record_event(ctx.engine.storage.as_ref(), &event).await;
    let auto_approve = ctx
        .engine
        .storage
        .get_setting(&format!("group_security:{}", chat.id.0))
        .await
        .ok()
        .flatten()
        .and_then(|v| v.get("auto_approve_join").and_then(|b| b.as_bool()))
        .unwrap_or(false);
    if auto_approve {
        let _ = bot.approve_chat_join_request(chat.id, req.from.id).await;
    }
    Ok(())
}

