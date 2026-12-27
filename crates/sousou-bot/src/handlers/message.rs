//! 消息处理：搜索、命令、私聊流程与群管入口。
use super::*;
use dashmap::DashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::LazyLock;
// `Duration` 已由 `handlers.rs` 的 `use tokio::time::Duration` 经 `use super::*` 带入，
// 这里只取 `Instant`，避免同名类型重复导入（E0252）。
use std::time::Instant;

/// 每条消息固定 2-3 次 PG 中的两次写入/读取的本地节流：同一 uid 的
/// `tg_users` 展示资料（昵称 / @username）相同内容在窗口内只写一次。
/// 昵称/用户名在 Telegram 侧变化时内容指纹变化，会立刻突破窗口重新落库，
/// 因此不存在「昵称变更被延迟 60s 覆盖」的问题。
const PROFILE_WRITE_TTL: Duration = Duration::from_secs(60);
static PROFILE_WRITE_LAST: LazyLock<DashMap<i64, (u64, Instant)>> =
    LazyLock::new(DashMap::new);

/// 封禁拦截读取的短 TTL 缓存：同一 uid 30s 内复用上一次的封禁判定结果。
/// 封禁生效到拦截之间最多 30s 窗口，与 `sub_bot.rs` 的 30s 缓存同量级；
/// `callbacks.rs` / MiniApp 入口仍是独立实时读取，不受此缓存影响。
const BAN_READ_TTL: Duration = Duration::from_secs(30);
static BAN_READ_CACHE: LazyLock<DashMap<i64, (Instant, Option<sousou_core::UserBan>)>> =
    LazyLock::new(DashMap::new);

/// 与 `sub_bot.rs::token_fingerprint` 同口径的内容指纹。
fn profile_fingerprint(tg_user_id: i64, username: &str, nickname: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    tg_user_id.hash(&mut hasher);
    username.hash(&mut hasher);
    nickname.hash(&mut hasher);
    hasher.finish()
}

/// 用户展示资料缓存（昵称 / @username）：每条消息顺手刷新，但相同内容在
/// 60s 窗口内只写一次库，避免每条消息都产生一次 PG 写。
async fn maybe_write_user_profile(
    storage: &dyn sousou_core::StorageRepository,
    tg_user_id: i64,
    username: &str,
    nickname: &str,
) {
    let fp = profile_fingerprint(tg_user_id, username, nickname);
    let now = Instant::now();
    let mut skip = false;
    {
        if let Some(last) = PROFILE_WRITE_LAST.get(&tg_user_id) {
            if last.0 == fp && now.duration_since(last.1) < PROFILE_WRITE_TTL {
                skip = true;
            }
        }
    }
    if skip {
        return;
    }
    PROFILE_WRITE_LAST.insert(tg_user_id, (fp, now));
    let _ = storage.upsert_user_profile(&sousou_core::TgUserProfile {
        tg_user_id,
        username: username.to_string(),
        nickname: nickname.to_string(),
    })
    .await;
}

/// 读取用户封禁记录，带 30s 本地缓存（缓存的是「上一次读到的结果」，含
/// `None`，因此解封后同样最多 30s 内恢复放行）。
async fn get_user_ban_cached(
    storage: &dyn sousou_core::StorageRepository,
    tg_user_id: i64,
) -> Result<Option<sousou_core::UserBan>> {
    let now = Instant::now();
    if let Some(entry) = BAN_READ_CACHE.get(&tg_user_id) {
        let (at, cached) = entry.value();
        if now.duration_since(*at) < BAN_READ_TTL {
            return Ok(cached.clone());
        }
    }
    let result = storage.get_user_ban(tg_user_id).await?;
    BAN_READ_CACHE.insert(tg_user_id, (now, result.clone()));
    Ok(result)
}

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

    // 群内搜索门禁（/s /so 命令与普通消息共用同一套门禁）。
    if is_group && (!trimmed.starts_with('/') || group_search_cmd) {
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
            if group_search_cmd {
                bot.send_message(msg.chat.id, "🔒 群内搜索未开启，群主或管理员可发送 /config 开启。").await?;
            }
            return Ok(());
        }
        let candidate = if group_search_cmd {
            command_args(trimmed, command_head(trimmed)).unwrap_or("").to_string()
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

        }
    }

    if trimmed.starts_with('/') {
        let name = command_head(trimmed).trim_start_matches('/').to_ascii_lowercase();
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
                    &bot, &ctx, &msg, user_id, &user_label(&msg), action_id.as_str(),
                    input, None,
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
    send_search(&bot, &ctx, &actor, None, msg.chat.id, &query_text, &user_label(&msg), group).await?;
    Ok(())
}
