//! 群内命令与群管命令模块：搜索命令、群管配置、群内搜索发送。
//! 从 handlers.rs 按命令用例纵切，父模块按原路径重新导出共享 helper。

use super::*;

/// `/s 关键词` / `/so 关键词` / `/search 关键词`：群内显式搜索命令。
pub(crate) fn parse_group_search_command(text: &str) -> Option<String> {
    for prefix in ["/s", "/so", "/search"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            if rest.is_empty() {
                continue;
            }
            let first = rest.chars().next().unwrap_or(' ');
            if first.is_whitespace() {
                let q = rest.trim();
                if !q.is_empty() {
                    return Some(q.to_string());
                }
            } else if first == '@' {
                if let Some((_, q)) = rest.split_once(char::is_whitespace) {
                    let q = q.trim();
                    if !q.is_empty() {
                        return Some(q.to_string());
                    }
                }
            }
        }
    }
    None
}

/// 取命令头（去掉参数和 @bot 后缀），例如 `/start@my_bot` → `/start`。
pub(crate) fn command_head(text: &str) -> &str {
    text.split_whitespace()
        .next()
        .unwrap_or("")
        .split('@')
        .next()
        .unwrap_or("")
}

/// 精确匹配命令名并返回参数部分；不匹配返回 None。
pub(crate) fn command_args<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let head = text.split_whitespace().next()?;
    let cmd = head.split('@').next().unwrap_or(head);
    cmd.eq_ignore_ascii_case(name).then(|| text[head.len()..].trim())
}

/// 管理命令目标：优先回复消息的作者，其次第一个数字参数（用户 ID）。
pub(crate) fn command_target(msg: &Message, args: &str) -> Option<i64> {
    if let Some(reply) = msg.reply_to_message() {
        if let Some(user) = reply.from.as_ref() {
            if !user.is_bot {
                return Some(user.id.0 as i64);
            }
        }
    }
    args.split_whitespace().next().and_then(|s| s.parse::<i64>().ok())
}

pub(crate) fn warn_store_key(chat_id: i64) -> String {
    format!("group_warns:{}", chat_id)
}

/// 群管治理命令：/warn /unwarn /warns /mute /unmute /ban /unban /kick /del。
pub(crate) async fn handle_group_admin_command(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
) -> std::result::Result<bool, teloxide::RequestError> {
    let Some(text) = msg.text() else {
        return Ok(false);
    };
    let trimmed = text.trim();
    if !trimmed.starts_with('/') {
        return Ok(false);
    }
    let first = trimmed.split_whitespace().next().unwrap_or("");
    let cmd = first.split('@').next().unwrap_or(first).to_ascii_lowercase();
    let is_mod = matches!(
        cmd.as_str(),
        "/warn" | "/unwarn" | "/warns" | "/mute" | "/unmute" | "/ban" | "/unban" | "/kick" | "/del"
    );
    if !is_mod {
        return Ok(false);
    }
    let args = trimmed.splitn(2, char::is_whitespace).nth(1).unwrap_or("").trim();
    let is_admin = is_chat_admin(bot, msg.chat.id, uid).await;
    if !is_admin && cmd != "/warns" {
        bot.send_message(msg.chat.id, "🔒 只有群主或管理员可以使用该管理命令。").await?;
        return Ok(true);
    }
    if cmd == "/del" {
        let Some(reply) = msg.reply_to_message() else {
            bot.send_message(msg.chat.id, "🗑 请回复要删除的消息后发送 /del。").await?;
            return Ok(true);
        };
        let _ = bot.delete_message(msg.chat.id, reply.id).await;
        let _ = bot.delete_message(msg.chat.id, msg.id).await;
        return Ok(true);
    }
    if cmd == "/warns" {
        let target = command_target(msg, args).unwrap_or(uid);
        let warns = ctx
            .engine
            .storage
            .get_setting(&warn_store_key(msg.chat.id.0))
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| serde_json::json!({}));
        let count = warns
            .get(target.to_string())
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        bot.send_message(msg.chat.id, format!("📋 用户 {} 当前警告次数：{}", target, count)).await?;
        return Ok(true);
    }
    let Some(target) = command_target(msg, args) else {
        bot.send_message(
            msg.chat.id,
            format!("请回复目标消息或提供用户数字 ID 后使用 {}。", cmd),
        )
        .await?;
        return Ok(true);
    };
    let mut reply = String::new();
    match cmd.as_str() {
        "/warn" => {
            let key = warn_store_key(msg.chat.id.0);
            let mut warns = ctx
                .engine
                .storage
                .get_setting(&key)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| serde_json::json!({}));
            if !warns.is_object() {
                warns = serde_json::json!({});
            }
            let count = warns.get(target.to_string()).and_then(|v| v.as_i64()).unwrap_or(0) + 1;
            warns[target.to_string()] = serde_json::json!(count);
            let _ = ctx.engine.storage.put_setting(&key, &warns).await;
            reply = format!("⚠️ 已警告用户 {}（累计 {} 次）", target, count);
        }
        "/unwarn" => {
            let key = warn_store_key(msg.chat.id.0);
            let mut warns = ctx
                .engine
                .storage
                .get_setting(&key)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| serde_json::json!({}));
            if let Some(obj) = warns.as_object_mut() {
                obj.remove(&target.to_string());
                let _ = ctx.engine.storage.put_setting(&key, &warns).await;
            }
            reply = format!("✅ 已清除用户 {} 的警告记录", target);
        }
        "/mute" => {
            let _ = bot
                .restrict_chat_member(msg.chat.id, UserId(target as u64), ChatPermissions::empty())
                .await;
            reply = format!("🔇 已禁言用户 {}", target);
        }
        "/unmute" => {
            let _ = bot
                .restrict_chat_member(msg.chat.id, UserId(target as u64), ChatPermissions::all())
                .await;
            reply = format!("🔊 已解除用户 {} 的禁言", target);
        }
        "/ban" => {
            let _ = bot.ban_chat_member(msg.chat.id, UserId(target as u64)).await;
            reply = format!("🚫 已封禁用户 {}", target);
        }
        "/unban" => {
            let _ = bot.unban_chat_member(msg.chat.id, UserId(target as u64)).await;
            reply = format!("✅ 已解封用户 {}", target);
        }
        "/kick" => {
            let _ = bot.ban_chat_member(msg.chat.id, UserId(target as u64)).await;
            let _ = bot.unban_chat_member(msg.chat.id, UserId(target as u64)).await;
            reply = format!("👢 已踢出用户 {}", target);
        }
        _ => {}
    }
    let _ = ctx
        .engine
        .storage
        .append_audit_log(
            "group.moderation",
            &format!("{}:{}", msg.chat.id.0, target),
            &serde_json::json!({ "actor": uid, "action": cmd, "target": target, "chat_id": msg.chat.id.0 }),
        )
        .await;
    if !reply.is_empty() {
        bot.send_message(msg.chat.id, reply).await?;
    }
    Ok(true)
}
pub(crate) fn user_label(msg: &Message) -> String {
    msg.from
        .as_ref()
        .map(|u| match &u.username {
            Some(uname) => format!("@{uname}"),
            None => u.full_name(),
        })
        .unwrap_or_default()
}

/// 关键词长度单位：半角 ASCII 按 1，全角/其他字符按 2（与 itboy 门禁口径一致）。
pub(crate) fn search_text_units(text: &str) -> usize {
    text.chars()
        .map(|c| if (c as u32) <= 0x7F { 1 } else { 2 })
        .sum()
}

/// Runs a search and posts the first result page. In groups the reply quotes the
/// question, is sent silently and is removed after `auto_delete_secs`.
/// 结果/广告链接通过唯一 TrafficLinkBuilder 签发，渲染层不自行拼跳转 URL。
pub(crate) async fn send_search(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    actor: &ActorContext,
    initial_token: Option<String>,
    chat_id: ChatId,
    query_text: &str,
    user_name: &str,
    group: Option<(i64, MessageId, u32)>,
) -> std::result::Result<(), teloxide::RequestError> {
    let started = std::time::Instant::now();
    let uid = actor.tg_user_id.filter(|v| *v > 0);
    let base_token = query_token(query_text);
    let chat_title = if group.is_some() {
        ctx.engine
            .storage
            .get_group_settings(chat_id.0)
            .await
            .ok()
            .flatten()
            .map(|g| g.chat_title)
            .unwrap_or_default()
    } else {
        "私聊".to_string()
    };
    let task = ctx
        .engine
        .storage
        .create_search_task(&SearchTask {
            query_token: base_token.clone(),
            entry_kind: actor.entry_kind.as_str().to_string(),
            traffic_token: initial_token.clone(),
            bot_id: ctx.bot_id,
            bot_username: ctx.endpoint.username.clone(),
            chat_id: chat_id.0,
            chat_title,
            source_group_id: group.map(|g| g.0),
            tg_user_id: uid,
            user_name: user_name.to_string(),
            keyword: query_text.to_string(),
            filters: serde_json::json!({
                "sort": "relevance",
                "page_size": 8,
                "minor_filter": false,
            }),
            status: "running".to_string(),
            ..Default::default()
        })
        .await
        .ok();
    let qid = if let Some(t) = &task {
        let unique = t.id.to_string();
        if let Err(e) = ctx.engine.storage.set_search_task_token(t.id, &unique).await {
            warn!("could not persist search task token: {e}");
        }
        unique
    } else {
        if let Err(e) = ctx.engine.storage.put_query_token(&base_token, query_text).await {
            warn!("could not persist fallback query token: {e}");
        }
        base_token.clone()
    };

    let req = SearchRequest {
        raw_query: query_text.to_string(),
        category_filter: None,
        video_filter: VideoSubFilter::All,
        facets: Default::default(),
        branch_filter: None,
        minor_filter: false,
        sort_mode: SortMode::Relevance,
        cursor: None,
        page_size: 8,
        tg_user_id: uid,
        source_group_id: group.map(|(gid, _, _)| gid),
        bot_profile: ctx.endpoint.profile_mode,
        bot_username: ctx.endpoint.username.clone(),
        explain: false,
        record_search_log: true,
        search_task_id: task.as_ref().map(|t| t.id),
        entry_kind: actor.entry_kind.as_str().to_string(),
        traffic_token: initial_token.clone(),
        identity_source: actor.identity_source.as_str().to_string(),
    };
    let trace = TrafficRef {
        traffic_token: initial_token.clone(),
        search_task_id: task.as_ref().map(|t| t.id),
        ..Default::default()
    };

    // 第三方搜索只作为采集适配器，不直接进入搜索结果页（当前不做搜索时聚合）。
    let search_result = ctx.engine.search(req.clone()).await;

    match search_result {
        Ok(resp) => {
            let builder = crate::render_frame::live_link_builder(ctx);
            let tracked = build_search_tracked_links(&resp, &req, actor, &trace, &builder).await;
            let page = render_search_page(
                &resp,
                &req,
                &qid,
                ctx.endpoint.companion_bot_username.as_deref(),
                Some(&tracked),
                if group.is_some() { PageContext::Group } else { PageContext::Private },
            );
            let (html, kb) = crate::render_frame::page_parts_tracked(
                ctx,
                actor,
                actor.entry_kind,
                &trace,
                page,
            )
            .await;
            let mut send = bot
                .send_message(chat_id, html)
                .parse_mode(ParseMode::Html)
                .disable_link_preview(true)
                .reply_markup(kb);
            if let Some((_, question_id, _)) = group {
                send = send.reply_parameters(ReplyParameters::new(question_id)).disable_notification(true);
            }
            let sent = match send.await {
                Ok(sent) => sent,
                Err(e) => {
                    if let Some(t) = &task {
                        let _ = ctx
                            .engine
                            .storage
                            .complete_search_task(
                                t.id,
                                "failed",
                                resp.hits.len() as i32,
                                started.elapsed().as_millis() as i64,
                                None,
                                &e.to_string(),
                            )
                            .await;
                    }
                    return Err(e);
                }
            };

            if let Some(t) = &task {
                let _ = ctx
                    .engine
                    .storage
                    .complete_search_task(
                        t.id,
                        "done",
                        resp.hits.len() as i32,
                        started.elapsed().as_millis() as i64,
                        Some(sent.id.0),
                        "",
                    )
                    .await;
            }

            // 群内自动清理改由持久化出站任务执行（重启不丢、遵守租约）。
            if let Some((_, _, auto_delete_secs)) = group.filter(|g| g.2 > 0) {
                crate::jobs::enqueue_delete_message(
                    ctx,
                    chat_id.0,
                    sent.id.0,
                    auto_delete_secs,
                    task.as_ref().map(|t| t.id),
                )
                .await;
            }
        }
        Err(SousouError::SafetyBlocked(_)) => {
            if let Some(t) = &task {
                let _ = ctx
                    .engine
                    .storage
                    .complete_search_task(
                        t.id,
                        "failed",
                        0,
                        started.elapsed().as_millis() as i64,
                        None,
                        "safety_blocked",
                    )
                    .await;
            }
            bot.send_message(chat_id, "⛔ 查询包含平台违禁红线词汇，已拦截。").await?;
        }
        Err(e) => {
            warn!("Search execution error: {e}");
            if let Some(t) = &task {
                let _ = ctx
                    .engine
                    .storage
                    .complete_search_task(
                        t.id,
                        "failed",
                        0,
                        started.elapsed().as_millis() as i64,
                        None,
                        &e.to_string(),
                    )
                    .await;
            }
        }
    }
    Ok(())
}

/// True when `user_id` is the creator or an administrator of the chat.
pub(crate) async fn is_chat_admin(bot: &TgBot, chat_id: ChatId, user_id: i64) -> bool {
    bot.get_chat_member(chat_id, UserId(user_id as u64))
        .await
        .map(|m| m.is_privileged())
        .unwrap_or(false)
}

/// The group's creator, who receives the search revenue share. Falls back to `fallback`
/// (an admin who acted) when Telegram hides the creator.
pub(crate) async fn resolve_group_owner(bot: &TgBot, chat_id: ChatId, fallback: Option<i64>) -> Option<i64> {
    if let Ok(admins) = bot.get_chat_administrators(chat_id).await {
        if let Some(owner) = admins.iter().find(|m| m.is_owner()) {
            return Some(owner.user.id.0 as i64);
        }
    }
    fallback
}

/// Loads the group's settings, creating them on first use, and re-binds the revenue
/// owner to the actual creator if the stored owner is no longer an admin (e.g. rows
/// claimed by an arbitrary member before ownership was verified).
pub(crate) async fn ensure_group_settings(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat: &teloxide::types::Chat,
    acting_admin: Option<i64>,
) -> GroupSettings {
    let existing = ctx.engine.storage.get_group_settings(chat.id.0).await.ok().flatten();
    let owner_still_valid = match &existing {
        Some(gs) => is_chat_admin(bot, chat.id, gs.owner_tg_uid).await,
        None => false,
    };
    let mut gs = existing.unwrap_or(GroupSettings {
        chat_id: chat.id.0,
        chat_title: chat.title().unwrap_or("Group").to_string(),
        chat_username: chat.username().map(str::to_string),
        owner_tg_uid: 0,
        trigger_mode: "prefix".to_string(),
        auto_delete_secs: 60,
        allow_public_index: chat.username().is_some(),
        safe_mode: false,
        ..Default::default()
    });
    if !owner_still_valid {
        if let Some(owner) = resolve_group_owner(bot, chat.id, acting_admin).await {
            gs.owner_tg_uid = owner;
        }
    }
    gs.chat_title = chat.title().unwrap_or(&gs.chat_title).to_string();
    gs.chat_type = if chat.is_channel() { "channel".to_string() } else { "group".to_string() };
    if gs.owner_tg_uid != 0 {
        let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
    }
    gs
}
