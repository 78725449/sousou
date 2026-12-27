//! 群内消息的门禁与群卡片刷新。
//!
//! 从 `handlers/message.rs` 按职责纵切：`handle_message` 负责主链（私聊/命令/
//! 搜索入口），这里只回答「这条群消息能不能进搜索链」以及「群卡片该不该刷新」。
//! 两者共用 `GROUP_CARD_REFRESH`（`handlers/mod.rs` 定义）与群设置读取。

use super::*;

/// 群内搜索门禁：/s /so 命令与普通消息共用同一套规则（是否开启搜索、
/// 关键词长度上限、按用户 / 按群的每分钟频率限制，管理员可豁免）。
/// 返回 `false` 表示这条群消息不应进入搜索链（可静默忽略，或已删原消息）。
pub(super) async fn group_search_allowed(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    trimmed: &str,
    group_search_cmd: bool,
    uid_value: i64,
) -> bool {
    let gs = ctx
        .engine
        .storage
        .get_group_settings(msg.chat.id.0)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    if !gs.search_enabled {
        if group_search_cmd {
            let _ = bot
                .send_message(
                    msg.chat.id,
                    "🔒 群内搜索未开启，群主或管理员可发送 /config 开启。",
                )
                .await;
        }
        return false;
    }
    let candidate = if group_search_cmd {
        command_args(trimmed, command_head(trimmed))
            .unwrap_or("")
            .to_string()
    } else if gs.trigger_mode == "prefix" {
        match ctx
            .group_prefixes
            .iter()
            .find_map(|p| trimmed.strip_prefix(p))
        {
            Some(rest) if !rest.trim().is_empty() => rest.trim().to_string(),
            _ => return false,
        }
    } else if gs.trigger_mode == "off" {
        return false;
    } else {
        trimmed.to_string()
    };
    if gs.search_max_units > 0 && search_text_units(&candidate) > gs.search_max_units as usize {
        let exempt = gs.admin_exempt && is_chat_admin(bot, msg.chat.id, uid_value).await;
        if !exempt {
            // 超长关键词：能删就删原消息，否则静默忽略。
            let _ = bot.delete_message(msg.chat.id, msg.id).await;
            return false;
        }
    }
    let user_recent = ctx
        .engine
        .storage
        .count_recent_search_tasks_by_user(uid_value, Some(msg.chat.id.0), 60)
        .await
        .unwrap_or(0);
    if gs.search_rate_per_user_min > 0 && user_recent >= gs.search_rate_per_user_min as i64 {
        let exempt = gs.admin_exempt && is_chat_admin(bot, msg.chat.id, uid_value).await;
        if !exempt {
            return false;
        }
    }
    let chat_recent = ctx
        .engine
        .storage
        .count_recent_search_tasks_by_chat(msg.chat.id.0, 60)
        .await
        .unwrap_or(0);
    if gs.search_rate_per_chat_min > 0 && chat_recent >= gs.search_rate_per_chat_min as i64 {
        return false;
    }
    true
}

/// 顺手刷新公开群的群卡片：Bot 在群里活跃期间，每个群最多每
/// `GROUP_CARD_REFRESH` 刷新一次（隐私模式关闭的 Bot 看得到每条消息），
/// 且仅在该群允许公开收录时才写。成员数取 API 返回值，不用占位数字。
pub(super) async fn refresh_group_card(bot: &TgBot, ctx: &BotRuntimeContext, msg: &Message) {
    let Some(uname) = msg.chat.username() else {
        return;
    };
    let due = ctx
        .group_card_seen
        .get(&msg.chat.id.0)
        .map(|t| t.elapsed() >= GROUP_CARD_REFRESH)
        .unwrap_or(true);
    if !due {
        return;
    }
    ctx.group_card_seen
        .insert(msg.chat.id.0, std::time::Instant::now());
    let allowed = ctx
        .engine
        .storage
        .get_group_settings(msg.chat.id.0)
        .await
        .ok()
        .flatten()
        .map(|g| g.allow_public_index)
        .unwrap_or(true);
    if !allowed {
        return;
    }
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
