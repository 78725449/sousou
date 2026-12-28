//! 群管模块运行时：违禁词、链接/转发清理、反刷屏、入群验证、欢迎消息。
//! 配置来自 `group_settings` 与 `group_security:<chat_id>`（与 MiniApp 群组配置/策略同一数据源）。

use crate::handlers::{is_chat_admin, BotRuntimeContext, TgBot};
use chrono::Utc;
use dashmap::DashMap;
use sousou_core::{
    ActorContext, AttributionLevel, ChatKind, EntryKind, IdentitySource, MintRequest, TrafficEvent,
    TrafficPurpose, TrafficRef, TrafficToken, TRAFFIC_EVENT_VERIFIED,
};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use teloxide::prelude::*;
use teloxide::types::{ChatPermissions, InlineKeyboardButton, InlineKeyboardMarkup, ParseMode};

static FLOOD_WINDOW: OnceLock<DashMap<(i64, i64), Vec<Instant>>> = OnceLock::new();

/// `FLOOD_WINDOW` 条目数超过该值时做一次整体过期清理（否则只有被查询的 key 会被 retain，
/// 其它 key 永不清理 → 内存只增不减，见 S-7）。
const FLOOD_WINDOW_SWEEP_THRESHOLD: usize = 10_000;
/// 整体清理时判定「过期」的窗口上限：窗口逐个 key 传入（目前 10s），这里取一个更宽的值，
/// 只清掉明显已无用的条目，避免误清某个 key 正在使用的窗口。
const FLOOD_WINDOW_SWEEP_GRACE: Duration = Duration::from_secs(600);

/// 反刷屏计数（S-7）：**进程内**计数（`FLOOD_WINDOW` 是本进程的 `DashMap`）。
/// 多节点部署下每个 ingress 节点各自计数，阈值被放大 N 倍（`limit` 实际变成 `limit * N`）。
/// 跨节点需要接共享限流表（`rate_limit_budgets` / `try_claim_rate_limit_budget`），但那套是
/// 「预算租约」语义（owner + lease_until）不是按 key 的滑动窗口计数，且调用点是 sync 的
/// （`handle_group_message` 里的 `flood_hit` 计算），异步化要连带改调用点 → 本轮未做，只记录。
fn flood_exceeded(chat_id: i64, uid: i64, limit: usize, window: Duration) -> bool {
    let map = FLOOD_WINDOW.get_or_init(DashMap::new);
    let now = Instant::now();
    // 条目数超阈值时整体 retain 清理过期项（低频路径；每个 key 一个 Vec，10k 级别可接受）。
    if map.len() > FLOOD_WINDOW_SWEEP_THRESHOLD {
        map.retain(|_, stamps| {
            stamps.retain(|t| now.duration_since(*t) <= FLOOD_WINDOW_SWEEP_GRACE.max(window));
            !stamps.is_empty()
        });
    }
    let mut entry = map.entry((chat_id, uid)).or_default();
    entry.retain(|t| now.duration_since(*t) <= window);
    entry.push(now);
    entry.len() > limit
}

fn module_on(sec: &serde_json::Value, key: &str) -> bool {
    sec.get("modules")
        .and_then(|m| m.get(key))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn has_link(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("http://")
        || lower.contains("https://")
        || lower.contains("t.me/")
        || lower.contains("telegram.me/")
        || lower.contains("www.")
}

/// Handles group-level modules for one message. Returns `true` when the message was
/// consumed (deleted / answered) and must not fall through to search handling.
pub async fn handle_group_message(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
) -> Result<bool, teloxide::RequestError> {
    if !(msg.chat.is_group() || msg.chat.is_supergroup()) {
        return Ok(false);
    }
    let chat_id = msg.chat.id.0;
    let Ok(Some(settings)) = ctx.engine.storage.get_group_settings(chat_id).await else {
        return Ok(false);
    };
    let sec = ctx
        .engine
        .storage
        .get_setting(&format!("group_security:{}", chat_id))
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| serde_json::json!({}));

    // New members: optional captcha restriction + welcome message.
    if let Some(newcomers) = msg.new_chat_members().filter(|list| !list.is_empty()) {
        for user in newcomers.iter() {
            if user.is_bot {
                continue;
            }
            if settings.captcha_enabled {
                // 未验证前禁止发言；使用统一 traffic_tokens（group_verify, single_use）做挑战。
                let _ = bot
                    .restrict_chat_member(msg.chat.id, user.id, ChatPermissions::empty())
                    .await;
                let actor = ActorContext {
                    tg_user_id: Some(user.id.0 as i64),
                    identity_source: IdentitySource::TelegramMessage,
                    bot_id: ctx.bot_id,
                    bot_username: ctx.endpoint.username.clone(),
                    chat_id: Some(chat_id),
                    chat_type: if msg.chat.is_supergroup() { ChatKind::Supergroup } else { ChatKind::Group },
                    entry_kind: EntryKind::GroupModule,
                    display_name: user.full_name(),
                };
                let builder = crate::render_frame::live_link_builder(ctx);
                let callback_data = match builder
                    .mint_token(&MintRequest {
                        actor: &actor,
                        trace: &TrafficRef::default(),
                        purpose: TrafficPurpose::GroupVerify,
                        target_kind: "chat_verify",
                        target_ref: &chat_id.to_string(),
                        target_url: "",
                        entry_kind: EntryKind::GroupModule,
                        meta: serde_json::json!({ "chat_id": chat_id, "via": "captcha" }),
                    })
                    .await
                {
                    Ok(token) => format!("t:{}", token.token),
                    Err(e) => {
                        tracing::warn!("group verify token mint failed: {e}");
                        String::new()
                    }
                };
                if !callback_data.is_empty() {
                    let kb = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
                        "✅ 我不是机器人",
                        callback_data,
                    )]]);
                    let _ = bot
                        .send_message(msg.chat.id, format!("👋 {}，请点击下方按钮完成验证。", user.full_name()))
                        .reply_markup(kb)
                        .await;
                }
            }
        }
        if let Some(cfg) = &settings.welcome_config {
            let text = cfg.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();
            if !text.is_empty() {
                // X-9: 欢迎语是纯文本配置项（全仓没有「欢迎语支持 HTML」的设计/注释，
                // 默认值也是纯文本），但它被塞进 ParseMode::Html 里——一条含 `<` 的
                // 配置就会让 Telegram 返回 400 且整条欢迎语发不出去。这里做完整转义。
                let mut sent = bot
                    .send_message(msg.chat.id, crate::view_support::html_escape(text))
                    .parse_mode(ParseMode::Html);
                if let (Some(bt), Some(bu)) = (
                    cfg.get("button_text").and_then(|v| v.as_str()),
                    cfg.get("button_url").and_then(|v| v.as_str()),
                ) {
                    // 群公告/欢迎语面向所有成员，不绑定个人：使用匿名 Actor（uid=None）签公开 token。
                    let group_actor = ActorContext {
                        tg_user_id: None,
                        identity_source: IdentitySource::BotApi,
                        bot_id: ctx.bot_id,
                        bot_username: ctx.endpoint.username.clone(),
                        chat_id: Some(chat_id),
                        chat_type: if msg.chat.is_supergroup() { ChatKind::Supergroup } else { ChatKind::Group },
                        entry_kind: EntryKind::GroupModule,
                        display_name: String::new(),
                    };
                    let builder = crate::render_frame::live_link_builder(ctx);
                    let tracked = builder
                        .wrap_url(&group_actor, &TrafficRef::default(), bu, EntryKind::GroupModule)
                        .await
                        .unwrap_or_else(|_| bu.to_string());
                    if let Ok(url) = url::Url::parse(&tracked) {
                        sent = sent.reply_markup(InlineKeyboardMarkup::new(vec![vec![
                            InlineKeyboardButton::url(bt.to_string(), url),
                        ]]));
                    }
                }
                if let Ok(sent_msg) = sent.await {
                    let delete_after = cfg
                        .get("delete_after_secs")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    if delete_after > 0 {
                        crate::jobs::enqueue_delete_message(ctx, chat_id, sent_msg.id.0, delete_after, None).await;
                    }
                }
            }
        }
        return Ok(true);
    }

    let Some(from) = msg.from.as_ref() else {
        return Ok(false);
    };
    if from.is_bot {
        return Ok(false);
    }
    let uid = from.id.0 as i64;

    let text = msg.text().or_else(|| msg.caption()).unwrap_or("");
    let lower = text.to_lowercase();

    let shield_hit = settings
        .shield_words
        .iter()
        .any(|w| !w.trim().is_empty() && lower.contains(&w.trim().to_lowercase()));
    let link_hit = module_on(&sec, "link_cleanup") && has_link(text);
    let forward_hit = module_on(&sec, "forward_cleanup") && msg.forward_origin().is_some();
    let alias_hit = module_on(&sec, "channel_alias_cleanup") && msg.sender_chat.is_some();
    let flood_hit = module_on(&sec, "anti_flood") && flood_exceeded(chat_id, uid, 6, Duration::from_secs(10));

    if !(shield_hit || link_hit || forward_hit || alias_hit || flood_hit) {
        return Ok(false);
    }
    // 管理员豁免自动清理。
    if is_chat_admin(bot, msg.chat.id, uid).await {
        return Ok(false);
    }
    let _ = bot.delete_message(msg.chat.id, msg.id).await;
    Ok(true)
}


/// 完成群/频道验证挑战：校验令牌归属与成员状态，原子消费单次令牌，解除禁言并写 `verified`。
/// 同一 helper 供 callback 与 `/start <verify_token>` 共用。
pub async fn complete_group_verify(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    token: &TrafficToken,
    actor: &ActorContext,
    via: &str,
) -> Result<bool, teloxide::RequestError> {
    if token.purpose != TrafficPurpose::GroupVerify.as_str() {
        return Ok(false);
    }
    let Some(uid) = actor.tg_user_id.filter(|v| *v > 0) else {
        return Ok(false);
    };
    if token.creator_tg_uid != 0 && token.creator_tg_uid != uid {
        return Ok(false);
    }
    let chat_id = token
        .source_chat_id
        .or_else(|| token.meta.get("chat_id").and_then(|v| v.as_i64()));
    let Some(chat_id) = chat_id else {
        return Ok(false);
    };
    if !token.is_usable(Utc::now()) {
        return Ok(false);
    }
    let member = bot
        .get_chat_member(ChatId(chat_id), UserId(uid as u64))
        .await?;
    if !member.is_present() {
        return Ok(false);
    }
    let Some(consumed) = ctx
        .engine
        .storage
        .consume_traffic_token(&token.token)
        .await
        .ok()
        .flatten()
    else {
        return Ok(false);
    };
    let _ = bot
        .restrict_chat_member(ChatId(chat_id), UserId(uid as u64), ChatPermissions::all())
        .await;
    let mut event = TrafficEvent::new(
        TRAFFIC_EVENT_VERIFIED,
        actor,
        &TrafficRef::from_token(&consumed),
    )
    .with_attribution(AttributionLevel::Exact)
    .with_surface(via)
    .with_target("chat_verify", chat_id.to_string(), consumed.target_url.clone())
    .with_meta(serde_json::json!({ "via": via, "chat_id": chat_id }));
    event.source_chat_id = Some(chat_id);
    let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
    Ok(true)
}

/// 为群/频道邀请链接签发 `group_join` token（`target_ref` 存 Telegram invite_link URL）。
/// `handle_chat_member` / `handle_chat_join_request` 会用 `invite_link` 反查该 token 并精确归因。
pub async fn mint_group_join_token(
    ctx: &BotRuntimeContext,
    actor: &ActorContext,
    chat_id: i64,
    invite_link_url: &str,
    meta: serde_json::Value,
) -> Option<TrafficToken> {
    let invite_link_url = invite_link_url.trim();
    if invite_link_url.is_empty() {
        return None;
    }
    let mut meta = if meta.is_object() { meta } else { serde_json::json!({}) };
    if let Some(obj) = meta.as_object_mut() {
        obj.insert("chat_id".to_string(), serde_json::json!(chat_id));
    }
    let builder = crate::render_frame::live_link_builder(ctx);
    builder
        .mint_token(&MintRequest {
            actor,
            trace: &TrafficRef::default(),
            purpose: TrafficPurpose::GroupJoin,
            target_kind: "telegram_invite",
            target_ref: invite_link_url,
            target_url: invite_link_url,
            entry_kind: EntryKind::GroupModule,
            meta,
        })
        .await
        .ok()
}
