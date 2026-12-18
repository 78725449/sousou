use crate::menu::*;
use crate::pages::*;
use crate::render::{clean_title, escape_html, query_token, render_peer_preview_card, render_search_page, PageContext};
use chrono::Utc;
use sousou_algo::SafetySentinel;
use sousou_core::*;
use sousou_crawler::SnowballTarget;
use sousou_index::SearchEngine;
use std::sync::Arc;
use teloxide::{
    adaptors::{throttle::Limits, Throttle},
    payloads::{
        AnswerCallbackQuerySetters, AnswerInlineQuerySetters, EditMessageTextSetters,
        SendMessageSetters, SetChatMenuButtonSetters, SetMyCommandsSetters,
        SetMyDescriptionSetters, SetMyShortDescriptionSetters,
    },
    prelude::*,
    sugar::request::RequestLinkPreviewExt,
    types::{
        BotCommandScope, ChatMemberUpdated, ChosenInlineResult, InlineKeyboardButton,
        InlineKeyboardMarkup, InlineQueryResult, InlineQueryResultArticle, InlineQueryResultsButton,
        InlineQueryResultsButtonKind, InputMessageContent, InputMessageContentText, MenuButton,
        MessageId, ParseMode, ReplyParameters, WebAppInfo,
    },
};

/// Every bot goes through teloxide's throttle adaptor, which queues sends to stay inside
/// Telegram's documented limits (about 1 msg/s per chat, 20 msg/min per group, ~30 msg/s
/// overall) instead of running into 429s.
pub type TgBot = Throttle<Bot>;

/// Builds a Bot and applies the optional Telegram Bot API relay (`BOT_API_BASE` or
/// `TELOXIDE_API_URL`). The relay keeps the bot working where api.telegram.org is blocked.
fn bot_with_api_base(token: String) -> Bot {
    let bot = Bot::new(token);
    let base = std::env::var("BOT_API_BASE")
        .or_else(|_| std::env::var("TELOXIDE_API_URL"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match base {
        Some(base) => match Url::parse(&base) {
            Ok(url) => bot.set_api_url(url),
            Err(e) => {
                warn!("Ignoring invalid BOT_API_BASE/TELOXIDE_API_URL: {e}");
                bot
            }
        },
        None => bot,
    }
}

const GROUP_CARD_REFRESH: Duration = Duration::from_secs(6 * 3600);
use url::Url;
use tokio::sync::watch;
use tokio::time::Duration;
use tracing::{info, warn};


#[derive(Clone)]
pub struct BotRuntimeContext {
    pub endpoint: BotEndpointConfig,
    pub engine: Arc<SearchEngine>,
    pub group_prefixes: Vec<String>,
    pub public_base_url: Option<String>,
    pub withdraw_min_cents: i64,
    pub payment: Option<Arc<sousou_payments::PaymentService>>,
    /// user id -> (ForceReply prompt message id, created at) for custom recharge amounts.
    pub recharge_prompts: Arc<dashmap::DashMap<i64, (i32, std::time::Instant)>>,
    /// Last time each public group's card was refreshed from live chat activity.
    pub group_card_seen: Arc<dashmap::DashMap<i64, std::time::Instant>>,
    /// Bot 自身数字 ID（启动时 getMe 缓存），写入搜索任务台账。
    pub bot_id: i64,
}

/// Runs multiple Bot instances concurrently (`SafeIos` main bot + `FullAccess` video sub-bots)
/// backed by the same unified Rust `SearchEngine` and commercial wallet ledger.
pub struct MultiBotOrchestrator {
    config: AppConfig,
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
}

impl MultiBotOrchestrator {
    pub fn new(
        config: AppConfig,
        engine: Arc<SearchEngine>,
        payment: Option<Arc<sousou_payments::PaymentService>>,
    ) -> Self {
        Self { config, engine, payment }
    }

    pub fn spawn_all(&self, mut shutdown: watch::Receiver<bool>) {
        if self.config.bot_endpoints.is_empty() {
            info!("No TELOXIDE_TOKEN / BOT_MATRIX_CONFIG configured; Telegram Bot frontend idle (HTTP/Admin/Search active)");
            return;
        }

        for ep in &self.config.bot_endpoints {
            let bot: TgBot = bot_with_api_base(ep.token.clone()).throttle(Limits::default());
            let ep = ep.clone();
            let engine = self.engine.clone();
            let group_prefixes = self.config.group_search_prefixes.clone();
            let public_base_url = self.config.public_base_url.clone();
            let withdraw_min_cents = self.config.withdraw_min_cents;
            let payment = self.payment.clone();
            let mut rx = shutdown.clone();
            let job_rx = shutdown.clone();
            let uname = ep.username.clone();
            let mode = ep.profile_mode;

            tokio::spawn(async move {
                info!("Launching Telegram Bot @{} (mode={:?})", uname, mode);

                configure_bot_profile(&bot).await;
                let bot_id = bot.get_me().await.map(|m| m.id.0 as i64).unwrap_or(0);
                let ctx = BotRuntimeContext {
                    endpoint: ep.clone(),
                    engine: engine.clone(),
                    group_prefixes,
                    public_base_url: public_base_url.clone(),
                    withdraw_min_cents,
                    payment,
                    recharge_prompts: Arc::new(dashmap::DashMap::new()),
                    group_card_seen: Arc::new(dashmap::DashMap::new()),
                    bot_id,
                };

                if let Some(base) = public_base_url {
                    if base.starts_with("https://") {
                        let feed_url_str = format!("{}/feed", base.trim_end_matches('/'));
                        if let Ok(parsed_url) = Url::parse(&feed_url_str) {
                            let menu_btn = MenuButton::WebApp {
                                text: "🐾 刷热推".to_string(),
                                web_app: WebAppInfo { url: parsed_url },
                            };
                            match bot.set_chat_menu_button().menu_button(menu_btn).await {
                                Ok(_) => info!("Bound Telegram Mini App MenuButton -> {feed_url_str} on @{uname}"),
                                Err(e) => warn!("Failed to bind Mini App MenuButton on @{uname}: {e}"),
                            }
                        }
                    }
                }

                // 通用出站任务调度器（延迟删除等），与 Bot 消息处理解耦。
                crate::jobs::spawn_worker(bot.clone(), engine.clone(), uname.clone(), job_rx);

                let handler = dptree::entry()
                    .branch(Update::filter_message().endpoint(handle_message))
                    .branch(Update::filter_callback_query().endpoint(handle_callback))
                    .branch(Update::filter_inline_query().endpoint(handle_inline_query))
                    .branch(Update::filter_chosen_inline_result().endpoint(handle_chosen_inline_result))
                    .branch(Update::filter_my_chat_member().endpoint(handle_my_chat_member));

                let mut dispatcher = Dispatcher::builder(bot, handler)
                    .dependencies(dptree::deps![ctx])
                    .build();

                let token = dispatcher.shutdown_token();
                tokio::spawn(async move {
                    let _ = rx.changed().await;
                    let _ = token.shutdown();
                });

                dispatcher.dispatch().await;
            });
        }
        // Keep shutdown receiver used even when loop ends
        let _ = &mut shutdown;
    }
}

async fn handle_message(
    bot: TgBot,
    msg: Message,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let is_group = msg.chat.is_group() || msg.chat.is_supergroup();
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

    let Some(raw_text) = msg.text() else {
        return Ok(());
    };
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let uid = msg.from.as_ref().map(|u| u.id.0 as i64);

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

    // 群内搜索门禁（命令不拦截；内容拦截已在 group_modules 完成）。
    if is_group && !trimmed.starts_with('/') {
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
            return Ok(());
        }
        let candidate = if gs.trigger_mode == "prefix" {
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

    // Custom recharge flow: the wallet message was edited into an amount prompt.
    if !is_group {
        if let Some(user_id) = uid {
            if trimmed.eq_ignore_ascii_case("/cancel") {
                if let Some((_, (prompt_id, _))) = ctx.recharge_prompts.remove(&user_id) {
                    if bot
                        .edit_message_text(msg.chat.id, MessageId(prompt_id), "已取消充值。")
                        .await
                        .is_err()
                    {
                        bot.send_message(msg.chat.id, "已取消充值。").await?;
                    }
                    return Ok(());
                }
            }
            if !trimmed.starts_with('/') {
                if let Some((prompt_id, created_at)) = ctx.recharge_prompts.get(&user_id).map(|e| *e) {
                    let is_reply = msg
                        .reply_to_message()
                        .map(|m| m.id.0 == prompt_id)
                        .unwrap_or(false);
                    if created_at.elapsed() > std::time::Duration::from_secs(600) {
                        ctx.recharge_prompts.remove(&user_id);
                    } else if parse_recharge_amount(trimmed).is_some() || is_reply {
                        let Some(payment) = &ctx.payment else {
                            ctx.recharge_prompts.remove(&user_id);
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
                        ctx.recharge_prompts.remove(&user_id);
                        send_recharge_order(
                            &bot,
                            payment,
                            msg.chat.id,
                            user_id,
                            cents,
                            Some(MessageId(prompt_id)),
                        )
                        .await?;
                        return Ok(());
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
                    let peer = TgPeer {
                        id: msg.chat.id.0,
                        username: Some(uname.to_string()),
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
                        status: "active".to_string(),
                        tier: "E".to_string(),
                        tier_since: Some(chrono::Utc::now()),
                        quality_score: 0.5,
                        resident_account_id: None,
                        last_crawled_msg_id: msg.id.0,
                        last_message_at: Some(Utc::now()),
                        updated_at: Utc::now(),
                    };
                    let _ = ctx.engine.ingest_peer(peer).await;
                }
            }
        }
    }

    // Command Routing
    if trimmed.starts_with("/start") || trimmed.starts_with("/help") {
        // Deep-link payload: t.me/<bot>?start=<payload> arrives as "/start <payload>".
        let payload = trimmed.split_whitespace().nth(1).unwrap_or("");
        if let Some(token) = payload.strip_prefix("q_") {
            match ctx.engine.storage.get_query_token(token).await.ok().flatten() {
                Some(query) if !is_group => {
                    send_search(&bot, &ctx, msg.chat.id, &query, uid, &user_label(&msg), None).await?;
                    return Ok(());
                }
                _ => {}
            }
        }
        if payload == "ad_center" && !is_group {
            bot.send_message(msg.chat.id, AD_CENTER_TEXT).parse_mode(ParseMode::Html).await?;
            return Ok(());
        }
        if is_group {
            // "/start@bot add" after the user picked this group from a startgroup link;
            // onboarding itself happens in the my_chat_member handler.
            return Ok(());
        }
        let rows = start_menu_rows(&ctx).await;
        let welcome = root_welcome_text(&ctx).await;
        bot.send_message(msg.chat.id, welcome)
            .parse_mode(ParseMode::Html)
            .reply_markup(InlineKeyboardMarkup::new(rows))
            .await?;
        return Ok(());
    }

    // SOSO 私聊快捷命令：只做能力入口，不承载业务实现。
    if !is_group {
        if trimmed.eq_ignore_ascii_case("/hotkeys") {
            let (text, kb) = render_hot_page(&ctx, HotWindow::DEFAULT).await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
        if trimmed.eq_ignore_ascii_case("/rank") {
            let (text, kb) = render_rank_overview(&ctx).await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
        if trimmed.eq_ignore_ascii_case("/invite") {
            let Some(user_id) = uid else {
                return Ok(());
            };
            let (text, kb) = render_me_invite(&ctx, user_id, "menu|home").await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
    }

    if let Some(arg) = trimmed.strip_prefix("/newad") {
        let Some(user_id) = uid else {
            return Ok(());
        };
        let parts: Vec<&str> = arg.trim().split('|').map(str::trim).collect();
        if parts.len() < 4 {
            bot.send_message(
                msg.chat.id,
                "📢 <b>自助竞价投放用法</b>：\n<code>/newad 关键词1,关键词2 | 广告标题文案 | https://t.me/你的频道 | CPM出价美分(最低100)</code>\n\n💡 先发 <code>/wallet</code> 确认推广金余额充足（群主收益可1:1免损兑换）！",
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        }
        let keywords: Vec<String> = parts[0]
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let title = parts[1].to_string();
        let target_url = parts[2].to_string();
        let pricing = ctx
            .engine
            .storage
            .get_setting("ad_pricing")
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        let min_bid = pricing
            .get("min_bid_cents")
            .and_then(|v| v.as_i64())
            .unwrap_or(100)
            .max(1) as i32;
        let default_budget = pricing
            .get("default_daily_budget_cents")
            .and_then(|v| v.as_i64())
            .unwrap_or(100_000)
            .max(min_bid as i64);
        let bid_cpm: i32 = parts[3].parse().unwrap_or(min_bid).max(min_bid);

        if SafetySentinel::check_text(&title).is_err() || !target_url.starts_with("https://") {
            bot.send_message(msg.chat.id, "⛔ 广告标题触碰红线或链接非 https:// 格式，无法创建。")
                .await?;
            return Ok(());
        }
        let wallet = ctx.engine.storage.get_wallet(user_id).await.unwrap_or_default();
        if wallet.ad_balance_cents < bid_cpm as i64 {
            bot.send_message(
                msg.chat.id,
                format!(
                    "⚠️ 推广金余额不足（当前 <code>${:.2}</code>，至少需满足千次起投出价 <code>${:.2}</code>）。请发 <code>/wallet</code> 查看充值或兑换。",
                    wallet.ad_balance_cents as f64 / 100.0,
                    bid_cpm as f64 / 100.0
                ),
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        }
        let ad = AdCampaign {
            id: 0,
            owner_tg_uid: user_id,
            advertiser: format!("UID:{user_id}"),
            placement: "top_keyword".into(),
            keywords,
            match_mode: "broad".into(),
            title,
            target_url,
            is_nsfw: false,
            bid_cpm_cents: bid_cpm,
            daily_budget_cents: wallet.ad_balance_cents.min(default_budget) as i32,
            spent_today_cents: 0,
            impressions: 0,
            clicks: 0,
            // Self-serve creatives go through manual review before they can serve.
            audit_status: "pending".into(),
            is_active: true,
            ..Default::default()
        };
        if let Ok(cid) = ctx.engine.storage.create_ad_campaign(ad).await {
            bot.send_message(
                msg.chat.id,
                format!("📝 关键词竞价计划 <code>#{cid}</code> 已提交，物料审核通过后自动开始投放（按 CPM 实时从推广金扣费）。"),
            )
            .parse_mode(ParseMode::Html)
            .await?;
        }
        return Ok(());
    }

    if let Some(arg) = trimmed.strip_prefix("/report") {
        let body = arg.trim();
        if body.is_empty() {
            bot.send_message(msg.chat.id, "🚨 用法：<code>/report @违规频道名 举报原因</code>")
                .parse_mode(ParseMode::Html)
                .await?;
        } else {
            let (target, reason) = match body.split_once(char::is_whitespace) {
                Some((t, r)) => (t.trim(), r.trim()),
                None => (body, ""),
            };
            let reply = match ctx.engine.storage.create_report(uid, target, reason).await {
                Ok(id) => format!("✅ 感谢反馈，举报 <code>#{id}</code> 已进入风控审核队列。"),
                Err(e) => {
                    tracing::warn!("failed to store report: {e}");
                    "⚠️ 举报暂时提交失败，请稍后重试。".to_string()
                }
            };
            bot.send_message(msg.chat.id, reply).parse_mode(ParseMode::Html).await?;
        }
        return Ok(());
    }

    if let Some(arg) = trimmed.strip_prefix("/withdraw") {
        let Some(user_id) = uid else {
            return Ok(());
        };
        if is_group {
            bot.send_message(msg.chat.id, "🔒 为保护收款地址，请私聊机器人发送 /withdraw。").await?;
            return Ok(());
        }
        let parts: Vec<&str> = arg.split_whitespace().collect();
        let min_usdt = ctx.withdraw_min_cents as f64 / 100.0;
        let usage = format!(
            "🏦 <b>群主收益提现</b>\n<code>/withdraw 金额USDT 收款地址</code>\n例：<code>/withdraw 25 TXyz...</code>\n\n• 支持 USDT-TRC20（T 开头地址）与 TON\n• 最低 <code>${min_usdt:.2}</code>，提交后冻结对应收益，人工审核后打款\n• 不想等？发 /wallet 可 1:1 免手续费转为推广金"
        );
        let (Some(amount_str), Some(address)) = (parts.first(), parts.get(1)) else {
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
            bot.send_message(msg.chat.id, format!("⚠️ 单笔最低提现 <code>${min_usdt:.2}</code>。"))
                .parse_mode(ParseMode::Html)
                .await?;
            return Ok(());
        }
        let Some(chain) = withdrawal_chain_for_address(address) else {
            bot.send_message(msg.chat.id, "⚠️ 收款地址格式无法识别：请填写 USDT-TRC20（T 开头 34 位）或 TON 地址。")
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
        return Ok(());
    }

    if let Some(arg) = trimmed.strip_prefix("/submit") {
        let target_str = arg.trim();
        if target_str.is_empty() {
            bot.send_message(
                msg.chat.id,
                "📥 用法：<code>/submit @channel_username</code> 或 <code>/submit https://t.me/+InviteHash</code>",
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        }
        if SafetySentinel::check_text(target_str).is_err() {
            bot.send_message(msg.chat.id, "⛔ 触发安全红线规则，拒绝收录。")
                .await?;
            return Ok(());
        }
        let Some(uid) = uid else {
            bot.send_message(msg.chat.id, "⚠️ 无法识别提交人，请从个人账号或群管理员账号提交。").await?;
            return Ok(());
        };

        // 前置条件：机器人必须已在目标群/频道，且提交人必须是群主或管理员。
        // 私聊提交只接受公开 @username；群内提交优先使用当前群。
        let parsed = SnowballTarget::parse_single(target_str);
        let current_chat = target_str.is_empty()
            && (msg.chat.is_group() || msg.chat.is_supergroup() || msg.chat.is_channel());
        let target_info = if current_chat {
            None
        } else {
            match parsed.as_ref() {
                Some(SnowballTarget::PublicUsername(u)) => {
                    bot.get_chat(format!("@{u}")).await.ok()
                }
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
            bot.send_message(
                msg.chat.id,
                "⚠️ 无法从私聊核验目标。请先在目标群/频道内把机器人设为管理员，再在群内发送 <code>/submit</code>；或使用公开的 <code>@username</code>。",
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        };

        let bot_id = bot.get_me().await.map(|m| m.id.0 as i64).unwrap_or(0);
        let bot_admin = bot_id != 0 && is_chat_admin(&bot, chat_id, bot_id).await;
        let requester_admin = is_chat_admin(&bot, chat_id, uid).await;
        if !bot_admin || !requester_admin {
            bot.send_message(
                msg.chat.id,
                "⛔ 收录前置条件未满足：请先把机器人拉进群组/频道并设为管理员，再由群主或管理员提交。",
            )
            .await?;
            return Ok(());
        }

        let Some(username) = chat_username
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        else {
            bot.send_message(
                msg.chat.id,
                "⚠️ 该群组/频道没有公开用户名，暂不能加入日常采集队列。请先设置公开链接后再提交。",
            )
            .await?;
            return Ok(());
        };

        let members = bot
            .get_chat_member_count(chat_id)
            .await
            .map(|n| n as i32)
            .unwrap_or(0);
        if let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(chat_id.0).await {
            if !gs.bot_is_admin {
                gs.bot_is_admin = true;
                let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
            }
        }

        let existing = ctx
            .engine
            .storage
            .get_submission_review_by_chat(chat_id.0)
            .await
            .ok()
            .flatten();
        if let Some(existing) = existing {
            if existing.status == "approved" {
                bot.send_message(msg.chat.id, "ℹ️ 该群组/频道已经收录，无需重复提交。").await?;
                return Ok(());
            }
            if existing.status == "pending" || existing.status == "observing" {
                bot.send_message(
                    msg.chat.id,
                    "⏳ 该群组/频道已进入 3 天观察期，达标后会自动收录；期间请保持机器人为管理员。",
                )
                .await?;
                return Ok(());
            }
        }

        let review = match ctx
            .engine
            .storage
            .upsert_submission_review(&SubmissionReview {
                id: 0,
                chat_id: chat_id.0,
                chat_username: Some(username.to_string()),
                chat_title: chat_title.clone(),
                kind: if is_channel { "channel" } else { "group" }.to_string(),
                submitted_by: uid,
                member_count: members,
                bot_admin: true,
                status: "observing".to_string(),
                review_note: String::new(),
                corrected_kind: None,
                corrected_score: None,
                algorithm_score: 0.0,
                reviewed_by: None,
                reviewed_at: None,
                created_at: None,
                updated_at: None,
                source_bot_username: ctx.endpoint.username.clone(),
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
                bot.send_message(msg.chat.id, format!("⚠️ 写入审核队列失败：{e}")).await?;
                return Ok(());
            }
        };

        let _ = ctx
            .engine
            .storage
            .upsert_submission_observation(&sousou_core::SubmissionObservation {
                submission_id: review.id,
                started_at: chrono::Utc::now(),
                last_checked_at: None,
                sample_posts: 0,
                metric_score: 0.0,
                decision_source: String::new(),
                decided_at: None,
            })
            .await;

        let queue_target = SnowballTarget::PublicUsername(username.to_ascii_lowercase());
        let queued = ctx
            .engine
            .storage
            .enqueue_crawl_task(queue_target.to_crawl_task("owner_submit", 90, Some(uid)))
            .await
            .unwrap_or(false);
        let reply = format!(
            "✅ 已提交收录申请 <code>@{}</code>\n📥 已自动加入日常采集队列：{}\n🧾 审核编号：<code>#{}</code>\n审核通过后会按算法权重进入对应榜单。",
            escape_html(username),
            if queued { "已入队" } else { "已在队列/索引中" },
            review.id
        );
        bot.send_message(msg.chat.id, reply)
            .parse_mode(ParseMode::Html)
            .await?;
        return Ok(());
    }

    if trimmed.starts_with("/wallet") {
        let Some(user_id) = uid else {
            return Ok(());
        };
        if is_group {
            bot.send_message(msg.chat.id, "🔒 请私聊机器人发送 /wallet 查看余额和充值。")
                .await?;
            return Ok(());
        }
        let wallet = ctx.engine.storage.get_wallet(user_id).await.unwrap_or_default();
        let text = format!(
            "💰 <b>商业化推广与群主收益中心</b> (UID: <code>{}</code>)\n\n\
             📢 <b>广告推广金余额</b>：<code>${:.2} USDT</code>\n\
             🏆 <b>群主装机分成余额</b>：<code>${:.2} USDT</code> (累计赚取 ${:.2})\n\n\
             🚀 <b>拉新增长飞轮</b>：将本 Bot 拉入您的群聊并发送 <code>/config</code> 绑定群主，群成员每次搜索均可为您累计有效 UV 收益！收益可提现，或<b>一键 1:1 免手续费转为广告金</b>购买关键词置顶推广自家频道！\n\n💳 <b>充值</b>：<code>/recharge 10</code> 打开 USDT 收银台；自定义金额直接发 <code>/recharge 12.5</code>，支付成功后自动到账。",
            user_id,
            wallet.ad_balance_cents as f64 / 100.0,
            wallet.earning_balance_cents as f64 / 100.0,
            wallet.total_earned_cents as f64 / 100.0,
        );
        let mut wallet_rows = vec![vec![InlineKeyboardButton::callback(
            "🔄 一键将群收益 1:1 转为广告推广金",
            "w|swap_all",
        )]];
        if ctx.payment.is_some() {
            wallet_rows.push(vec![
                InlineKeyboardButton::callback("💳 充值 $10", "w|recharge|1000"),
                InlineKeyboardButton::callback("💳 充值 $50", "w|recharge|5000"),
                InlineKeyboardButton::callback("💳 充值 $100", "w|recharge|10000"),
            ]);
            wallet_rows.push(vec![InlineKeyboardButton::callback(
                "✏️ 自定义金额",
                "w|recharge|custom",
            )]);
        }
        let kb = InlineKeyboardMarkup::new(wallet_rows);
        bot.send_message(msg.chat.id, text)
            .parse_mode(ParseMode::Html)
            .reply_markup(kb)
            .await?;
        return Ok(());
    }

    if let Some(arg) = trimmed.strip_prefix("/recharge") {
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
                    "💳 <b>推广金充值</b>\n<code>/recharge 金额USDT</code>\n例：<code>/recharge 10</code>\n\n• 支持 {} / {}\n• 单笔 ${:.2} – ${:.2}\n• 支付成功后自动到账，发 <code>/wallet</code> 查看余额",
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
        send_recharge_order(&bot, payment, msg.chat.id, user_id, cents, None).await?;
        return Ok(());
    }

    if (trimmed.starts_with("/group_settings") || trimmed.starts_with("/config")) && is_group {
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
        let text = format!(
            "⚙️ <b>群搜索助手设置</b>\n• 搜索分成归属（群主）UID：<code>{}</code>\n• 群内搜索：<code>{}</code>\n• 触发方式：<code>{}</code>\n• 关键词上限：<code>{} 单位</code>\n• 限速：<code>{} 次/分/人 · {} 次/分/群</code>\n• 防刷屏自动销毁：<code>{} 秒</code>\n• 允许收录本群名片：<code>{}</code>",
            current.owner_tg_uid,
            if current.search_enabled { "开启" } else { "关闭" },
            if current.trigger_mode == "all" { "所有消息" } else { "前缀（搜 / s）" },
            current.search_max_units,
            current.search_rate_per_user_min,
            current.search_rate_per_chat_min,
            current.auto_delete_secs,
            if current.allow_public_index { "开启" } else { "关闭(保护私密群)" }
        );
        let kb = InlineKeyboardMarkup::new(vec![
            vec![
                InlineKeyboardButton::callback("切换 搜索开关", format!("g|srch|{}", msg.chat.id.0)),
                InlineKeyboardButton::callback("切换 全词/前缀 触发", format!("g|trig|{}", msg.chat.id.0)),
            ],
            vec![InlineKeyboardButton::callback("切换 私密群收录开关", format!("g|idx|{}", msg.chat.id.0))],
        ]);
        bot.send_message(msg.chat.id, text)
            .parse_mode(ParseMode::Html)
            .reply_markup(kb)
            .await?;
        return Ok(());
    }

    if trimmed.starts_with('/') {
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
    send_search(&bot, &ctx, msg.chat.id, &query_text, uid, &user_label(&msg), group).await?;
    Ok(())
}

const AD_CENTER_TEXT: &str = concat!(
    "📢 <b>搜搜广告中心</b>\n\n",
    "• 关键词置顶竞价：<code>/newad 关键词1,关键词2 | 广告标题 | https://t.me/你的频道 | CPM出价美分</code>\n",
    "• 广告需审核通过后投放，按千次展示从推广金实时扣费，余额用完自动停投\n",
    "• 发 /wallet 查看推广金余额；群主收益可 1:1 兑换推广金"
);

fn user_label(msg: &Message) -> String {
    msg.from
        .as_ref()
        .map(|u| match &u.username {
            Some(uname) => format!("@{uname}"),
            None => u.full_name(),
        })
        .unwrap_or_default()
}

/// 关键词长度单位：半角 ASCII 按 1，全角/其他字符按 2（与 itboy 门禁口径一致）。
fn search_text_units(text: &str) -> usize {
    text.chars()
        .map(|c| if (c as u32) <= 0x7F { 1 } else { 2 })
        .sum()
}

/// Runs a search and posts the first result page. In groups the reply quotes the
/// question, is sent silently and is removed after `auto_delete_secs`.
async fn send_search(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat_id: ChatId,
    query_text: &str,
    uid: Option<i64>,
    user_name: &str,
    group: Option<(i64, MessageId, u32)>,
) -> std::result::Result<(), teloxide::RequestError> {
    let started = std::time::Instant::now();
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
            source_kind: if group.is_some() { "bot_group" } else { "bot_private" }.to_string(),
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
            aggregation_state: "not_needed".to_string(),
            ..Default::default()
        })
        .await
        .ok();
    let qid = if let Some(t) = &task {
        let unique = format!("{base_token}-{}", t.id);
        if let Err(e) = ctx.engine.storage.set_search_task_token(t.id, &unique).await {
            warn!("could not persist unique query token: {e}");
        }
        unique
    } else {
        base_token
    };
    if let Err(e) = ctx.engine.storage.put_query_token(&qid, query_text).await {
        warn!("could not persist query token: {e}");
    }

    if !query_text.trim().is_empty() && !query_text.trim().starts_with('/') {
        let storage = ctx.engine.storage.clone();
        let keyword = query_text.to_string();
        let task_id = task.as_ref().map(|t| t.id);
        tokio::spawn(async move {
            let switches =
                sousou_crawler::collection::load_collection_switches(storage.as_ref()).await;
            if !switches.federation_search_enabled {
                if let Some(id) = task_id {
                    let _ = storage
                        .link_search_task_collection(id, None, "disabled")
                        .await;
                }
                return;
            }
            match sousou_crawler::collection::trigger_own_search_for_task(
                storage.as_ref(),
                &keyword,
                task_id,
            )
            .await
            {
                Ok(Some(ct)) => {
                    if let Some(id) = task_id {
                        let _ = storage
                            .link_search_task_collection(id, Some(ct.id), "queued")
                            .await;
                    }
                }
                _ => {
                    if let Some(id) = task_id {
                        let _ = storage
                            .link_search_task_collection(id, None, "not_needed")
                            .await;
                    }
                }
            }
        });
    }

    let req = SearchRequest {
        raw_query: query_text.to_string(),
        category_filter: None,
        video_filter: VideoSubFilter::All,
        facets: Default::default(),
        branch_filter: None,
        minor_filter: false,
        sort_mode: SortMode::Relevance,
        page: 1,
        page_size: 8,
        tg_user_id: uid,
        source_group_id: group.map(|(gid, _, _)| gid),
        bot_profile: ctx.endpoint.profile_mode,
        explain: false,
        record_search_log: true,
    };

    match ctx.engine.search(req.clone()).await {
        Ok(resp) => {
            let (html, kb) = render_search_page(
                &resp,
                &req,
                &qid,
                ctx.endpoint.companion_bot_username.as_deref(),
                if group.is_some() { PageContext::Group } else { PageContext::Private },
            );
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
async fn is_chat_admin(bot: &TgBot, chat_id: ChatId, user_id: i64) -> bool {
    bot.get_chat_member(chat_id, UserId(user_id as u64))
        .await
        .map(|m| m.is_privileged())
        .unwrap_or(false)
}

/// The group's creator, who receives the search revenue share. Falls back to `fallback`
/// (an admin who acted) when Telegram hides the creator.
async fn resolve_group_owner(bot: &TgBot, chat_id: ChatId, fallback: Option<i64>) -> Option<i64> {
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
async fn ensure_group_settings(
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

/// Fires when the bot itself is added to or removed from a chat.
async fn handle_my_chat_member(
    bot: TgBot,
    upd: ChatMemberUpdated,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let chat = &upd.chat;
    let is_channel = chat.is_channel();
    if !(chat.is_group() || chat.is_supergroup() || is_channel) {
        return Ok(());
    }
    let joined = upd.new_chat_member.is_present() && !upd.old_chat_member.is_present();
    let left = !upd.new_chat_member.is_present() && upd.old_chat_member.is_present();
    // Telegram also sends my_chat_member when the bot is promoted/demoted; keep this
    // flag in sync so the Mini App can enforce the "bot must be an admin" precondition.
    let bot_admin = upd.new_chat_member.is_present() && upd.new_chat_member.is_privileged();
    if left {
        if let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(chat.id.0).await {
            gs.trigger_mode = "off".to_string();
            gs.bot_is_admin = false;
            let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
        }
        info!("@{} was removed from group {}", ctx.endpoint.username, chat.id.0);
        return Ok(());
    }
    let adder = upd.from.id.0 as i64;
    let adder_is_admin = is_chat_admin(&bot, chat.id, adder).await;
    let mut gs = ensure_group_settings(&bot, &ctx, chat, adder_is_admin.then_some(adder)).await;
    if gs.bot_is_admin != bot_admin {
        gs.bot_is_admin = bot_admin;
        let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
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
        let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
    }
    info!("@{} joined group {} (owner {})", ctx.endpoint.username, chat.id.0, gs.owner_tg_uid);
    let prefixes = ctx.group_prefixes.iter().map(|p| p.trim()).collect::<Vec<_>>().join(" / ");
    let owner_line = if gs.owner_tg_uid != 0 {
        "搜索分成自动记到群主账户，群主私聊我发 /wallet 查看。".to_string()
    } else {
        "群主或管理员发 /config 即可开启搜索分成。".to_string()
    };
    bot.send_message(
        chat.id,
        format!(
            "👋 搜搜已加入本群！\n群成员发送「{prefixes} 关键词」即可搜索，结果 {} 秒后自动清理，不刷屏。\n{owner_line}",
            gs.auto_delete_secs
        ),
    )
    .disable_notification(true)
    .await?;
    Ok(())
}

/// Inline feedback (enable with BotFather /setinlinefeedback): the result a user
/// actually picked is a click signal for ranking.
async fn handle_chosen_inline_result(
    r: ChosenInlineResult,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    if let Some(doc_id) = r.result_id.strip_prefix("d:") {
        if let Ok(Some(doc)) = ctx.engine.storage.get_document(doc_id).await {
            let _ = ctx
                .engine
                .storage
                .record_click(&doc.doc_id, Some(r.from.id.0 as i64), doc.doc_kind)
                .await;
        }
    }
    Ok(())
}

/// Sets per-scope command menus and the profile texts shown before a chat starts.
async fn configure_bot_profile(bot: &TgBot) {
    use crate::commands::{published_for, CommandScope};
    let private = published_for(CommandScope::Private);
    let group_members = published_for(CommandScope::GroupMember);
    let group_admins = published_for(CommandScope::GroupAdmin);
    let _ = bot.set_my_commands(private).scope(BotCommandScope::AllPrivateChats).await;
    let _ = bot.set_my_commands(group_members).scope(BotCommandScope::AllGroupChats).await;
    let _ = bot.set_my_commands(group_admins).scope(BotCommandScope::AllChatAdministrators).await;
    let _ = bot
        .set_my_short_description()
        .short_description("TG 全网搜索：频道、群组、视频、番号一搜即达。拉进群还能给群主赚分成。")
        .await;
    let _ = bot
        .set_my_description()
        .description(
            "搜搜：Telegram 全网搜索引擎。\n\n发送关键词即可搜索频道、群组和视频；在任意聊天输入 @机器人 关键词 也能直接搜。\n\n把我拉进群，群成员发「搜 关键词」即可搜索，结果自动清理不刷屏，搜索分成归群主。",
        )
        .await;
}

async fn handle_callback(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let Some(data) = q.data.clone() else {
        return Ok(());
    };
    let uid = Some(q.from.id.0 as i64);
    let parts: Vec<&str> = data.split('|').collect();

    match parts.as_slice() {
        // Pagination / Branch Tab / Video Sub-Filter / Sort / Content-kind facet:
        // s|qid|cat|vsub|sort|page[|kind]
        ["s", qid, cat_str, vsub_str, sort_str, page_str, kind_rest @ ..] => {
            let kind_str: &str = kind_rest.first().copied().unwrap_or("all");
            let minor_filter = kind_rest.get(1).copied() == Some("1");
            let search_task = ctx
                .engine
                .storage
                .get_search_task_by_token(qid)
                .await
                .ok()
                .flatten();
            if let Some(task) = &search_task {
                let caller = q.from.id.0 as i64;
                if task.tg_user_id.is_some_and(|uid| uid != caller) {
                    let _ = bot
                        .answer_callback_query(q.id.clone())
                        .text("这不是你的搜索结果，请重新发送关键词。")
                        .show_alert(true)
                        .await;
                    return Ok(());
                }
                if task.expires_at.is_some_and(|at| at <= Utc::now()) {
                    let _ = bot
                        .answer_callback_query(q.id.clone())
                        .text("这条搜索已过期，请重新发送关键词。")
                        .show_alert(true)
                        .await;
                    return Ok(());
                }
            }
            let Some(raw_query) = ctx.engine.storage.get_query_token(qid).await.ok().flatten() else {
                let _ = bot
                    .answer_callback_query(q.id.clone())
                    .text("这条搜索已过期，请重新发送关键词。")
                    .show_alert(true)
                    .await;
                return Ok(());
            };
            if let Some(task) = &search_task {
                let payload = serde_json::json!({
                    "cat": cat_str,
                    "vsub": vsub_str,
                    "sort": sort_str,
                    "page": page_str,
                    "kind": kind_str,
                    "minor_filter": minor_filter,
                });
                let _ = ctx
                    .engine
                    .storage
                    .record_search_task_event(task.id, "callback", &payload)
                    .await;
            }
            let _ = bot.answer_callback_query(q.id.clone()).await;
            // Branch: channel | group | content. Legacy `video` tab -> content + kind=video.
            let cat: &str = cat_str;
            let (branch_filter, kind_from_legacy) = match cat {
                "" | "all" => (None, None),
                "video" => (Some("content".to_string()), Some("video")),
                other => (Some(other.to_string()), None),
            };
            let kind_eff: &str = if !kind_str.is_empty() && kind_str != "all" {
                kind_str
            } else {
                kind_from_legacy.unwrap_or("")
            };
            let mut facets = std::collections::BTreeMap::new();
            if !kind_eff.is_empty() {
                facets.insert("kind".to_string(), kind_eff.to_string());
            }
            let req = SearchRequest {
                raw_query,
                category_filter: DocKind::from_str_lossy(cat_str),
                branch_filter,
                video_filter: {
                    // Accept legacy codes (all/long/hd/sub/pack) plus profile-declared ones;
                    // unknown/disabled codes degrade to `all` (R-16).
                    let vsub: &str = vsub_str;
                    let parsed = VideoSubFilter::from_code(vsub);
                    let declared = sousou_algo::vertical::current()
                        .quick_filters()
                        .iter()
                        .any(|(c, _)| *c == vsub);
                    if vsub == "all" || parsed.code() == vsub || declared {
                        parsed
                    } else {
                        VideoSubFilter::All
                    }
                },
                facets,
                minor_filter,
                sort_mode: SortMode::from_code(sort_str),
                page: page_str.parse().unwrap_or(1),
                page_size: 8,
                tg_user_id: uid,
                source_group_id: None,
                bot_profile: ctx.endpoint.profile_mode,
                explain: false,
                record_search_log: false,
            };
            if let Ok(resp) = ctx.engine.search(req.clone()).await {
                let in_group = q.regular_message().map(|m| m.chat.is_group() || m.chat.is_supergroup()).unwrap_or(false);
                let (html, kb) = render_search_page(
                    &resp,
                    &req,
                    qid,
                    ctx.endpoint.companion_bot_username.as_deref(),
                    if in_group { PageContext::Group } else { PageContext::Private },
                );
                if let Some(message) = q.regular_message() {
                    let _ = bot
                        .edit_message_text(message.chat.id, message.id, html)
                        .parse_mode(ParseMode::Html)
                        .disable_link_preview(true)
                        .reply_markup(kb)
                        .await;
                }
            }
        }
        // 编排菜单：热搜时间窗筛选（今天 / 近三天 / 近七天 / 近一月 / 近三月），原地刷新文本与键盘。
        ["menu", "hot", win] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let window = HotWindow::from_code(win).unwrap_or(HotWindow::DEFAULT);
            let (text, kb) = render_hot_page(&ctx, window).await;
            if let Some(message) = q.regular_message() {
                let _ = bot
                    .edit_message_text(message.chat.id, message.id, text)
                    .reply_markup(kb)
                    .await;
            }
        }
        // 返回 /start 主菜单。
        ["menu", "home"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if let Some(message) = q.regular_message() {
                let rows = start_menu_rows(&ctx).await;
                let welcome = root_welcome_text(&ctx).await;
                let _ = bot
                    .edit_message_text(message.chat.id, message.id, welcome)
                    .parse_mode(ParseMode::Html)
                    .reply_markup(InlineKeyboardMarkup::new(rows))
                    .await;
            }
        }
        // 发现领域 -> 展开该领域关键词（点关键词才真正搜索）
        ["menu", "discover", idx_str] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let idx = idx_str.parse::<usize>().ok();
            let (text, kb) = render_discover_keywords(&ctx, idx).await;
            if let Some(message) = q.regular_message() {
                let _ = bot
                    .edit_message_text(message.chat.id, message.id, text)
                    .reply_markup(kb)
                    .await;
            }
        }
        // 多级菜单节点：menu|node|<id>
        ["menu", "node", id_str] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let Ok(node_id) = id_str.parse::<i64>() else {
                return Ok(());
            };
            let uid = q.from.id.0 as i64;
            let name = tg_display_name(&q.from);
            let open_new = menu_node_opens_new_message(&ctx, node_id).await;
            match render_menu_node(&ctx, uid, &name, node_id).await {
                Some((text, kb)) => {
                    if open_new {
                        if let Some(message) = q.regular_message() {
                            let _ = bot
                                .send_message(message.chat.id, text)
                                .parse_mode(ParseMode::Html)
                                .disable_link_preview(true)
                                .reply_markup(kb)
                                .await;
                        }
                    } else {
                        show_callback_page(&bot, &q, &text, kb).await;
                    }
                }
                None => {
                    let rows = start_menu_rows(&ctx).await;
                    if let Some(message) = q.regular_message() {
                        let welcome = root_welcome_text(&ctx).await;
                        let _ = bot
                            .edit_message_text(message.chat.id, message.id, welcome)
                            .parse_mode(ParseMode::Html)
                            .reply_markup(InlineKeyboardMarkup::new(rows))
                            .await;
                    }
                }
            }
        }
        // 编排菜单回调: menu|hot|discover|rank|help|me|earn
        ["menu", key] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if *key == "rank" {
                let (text, kb) = render_rank_overview(&ctx).await;
                show_callback_page(&bot, &q, &text, kb).await;
                return Ok(());
            }
            if *key == "hot" {
                let (text, kb) = render_hot_page(&ctx, HotWindow::DEFAULT).await;
                if let Some(message) = q.regular_message() {
                    let _ = bot
                        .edit_message_text(message.chat.id, message.id, text)
                        .reply_markup(kb)
                        .await;
                }
                return Ok(());
            }
            if *key == "discover" {
                let (text, kb) = render_discover_categories(&ctx).await;
                if let Some(message) = q.regular_message() {
                    let _ = bot
                        .edit_message_text(message.chat.id, message.id, text)
                        .reply_markup(kb)
                        .await;
                }
                return Ok(());
            }
            if *key == "me" {
                let uid = q.from.id.0 as i64;
                let name = tg_display_name(&q.from);
                let (text, kb) = match try_render_tree_page(&ctx, uid, &name, "me_overview").await {
                    Some(v) => v,
                    None => render_me_overview(&ctx, uid, &name).await,
                };
                show_callback_page(&bot, &q, &text, kb).await;
                return Ok(());
            }
            if *key == "earn" {
                let uid = q.from.id.0 as i64;
                let name = tg_display_name(&q.from);
                let (text, kb) = match try_render_tree_page(&ctx, uid, &name, "earn").await {
                    Some(v) => v,
                    None => render_earn_home(&ctx, uid).await,
                };
                show_callback_page(&bot, &q, &text, kb).await;
                return Ok(());
            }
            if *key == "help" {
                let uid = q.from.id.0 as i64;
                let name = tg_display_name(&q.from);
                let (text, kb) = match try_render_tree_page(&ctx, uid, &name, "help").await {
                    Some(v) => v,
                    None => render_help_home(&ctx).await,
                };
                show_callback_page(&bot, &q, &text, kb).await;
                return Ok(());
            }
            let text = match *key {
                "me" => "👤 我的：余额、充值、邀请、增长台与群频道资产都在「我的」菜单；收录用 /submit，举报用 /report。".to_string(),
                "earn" => "🎁 赚钱：把 Bot 拉进群，群成员每次搜索都能为群主累计 UV 收益；在「我的 → 邀请好友」查看、1:1 兑换推广金。".to_string(),
                _ => "🤝 直接发送关键词即可搜索；/submit 提交群组或频道收录。".to_string(),
            };
            if let Some(message) = q.regular_message() {
                let _ = bot.send_message(message.chat.id, text).await;
            }
        }
        // 群频道榜详情（点条目前 5 可直达搜索）
        ["rank", def_key] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_rank_board(&ctx, def_key).await;
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["help", "search"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_help_search(&ctx);
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["help", "index"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_help_index(&ctx);
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["help", "admin"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_help_admin();
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["help", "growth"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_help_growth();
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["help", "commands"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_help_commands();
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["help", "announce"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_help_announce();
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["help", "support"] => {
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text("联系客服：请私聊 @sousou_vip_bot 或在本 Bot 内发送 /report 留言。")
                .show_alert(true)
                .await;
        }
        ["help", "cmd_group"] => {
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text("请在群内发送 /config 打开群设置。")
                .show_alert(true)
                .await;
        }
        ["earn", "invite"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let (text, kb) = render_me_invite(&ctx, uid, "menu|earn").await;
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["earn", "badge"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_earn_badge();
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["earn", "bio"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_earn_bio();
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["earn", "claim_badge"] => {
            let uid = q.from.id.0 as i64;
            let msg = claim_promo_reward(&bot, &ctx, uid, "badge").await;
            let _ = bot.answer_callback_query(q.id.clone()).text(msg).show_alert(true).await;
        }
        ["earn", "claim_bio"] => {
            let uid = q.from.id.0 as i64;
            let msg = claim_promo_reward(&bot, &ctx, uid, "bio").await;
            let _ = bot.answer_callback_query(q.id.clone()).text(msg).show_alert(true).await;
        }
        ["me", "overview"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let name = tg_display_name(&q.from);
            let (text, kb) = match try_render_tree_page(&ctx, uid, &name, "me_overview").await {
                Some(v) => v,
                None => render_me_overview(&ctx, uid, &name).await,
            };
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "marketing"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let name = tg_display_name(&q.from);
            let (text, kb) = match try_render_tree_page(&ctx, uid, &name, "me_marketing").await {
                Some(v) => v,
                None => render_me_marketing(&ctx, uid).await,
            };
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "bills"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let (text, kb) = render_me_bills(&ctx, uid).await;
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "recharge", rest @ ..] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let name = tg_display_name(&q.from);
            let (text, kb) = match try_render_tree_page(&ctx, q.from.id.0 as i64, &name, "me_recharge").await {
                Some(v) => v,
                None => {
                    let back = if rest.first().copied() == Some("marketing") { "me|marketing" } else { "me|overview" };
                    render_me_recharge(back)
                }
            };
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "usdt"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let (text, kb) = render_me_usdt(&ctx);
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "okpay"] => {
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text("Okpay 付款即将上线，请选择 USDT (TRC20)。")
                .show_alert(true)
                .await;
        }
        ["me", "invite"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let name = tg_display_name(&q.from);
            let (text, kb) = match try_render_tree_page(&ctx, uid, &name, "me_invite").await {
                Some(v) => v,
                None => render_me_invite(&ctx, uid, "menu|me").await,
            };
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "growth"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let name = tg_display_name(&q.from);
            let (text, kb) = match try_render_tree_page(&ctx, uid, &name, "me_growth").await {
                Some(v) => v,
                None => render_me_growth(&ctx, uid).await,
            };
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "report"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let (text, kb) = render_me_report(&ctx, uid).await;
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "recall"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let (text, kb) = render_me_recall(&ctx, uid).await;
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "weekly"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let current = weekly_report_enabled(&ctx, uid).await;
            let key = format!("weekly_report:{}", uid);
            let _ = ctx.engine.storage.put_setting(&key, &serde_json::json!(!current)).await;
            let (text, kb) = render_me_report(&ctx, uid).await;
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "assets", kind] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let uid = q.from.id.0 as i64;
            let (text, kb) = render_me_assets(&ctx, uid, kind).await;
            show_callback_page(&bot, &q, &text, kb).await;
        }
        ["me", "ad", label] => {
            let msg = format!("{}：请在管理后台创建广告计划。", label);
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text(msg)
                .show_alert(true)
                .await;
        }
        ["me", "soon", label] => {
            let msg = format!("{}即将上线", label);
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text(msg)
                .show_alert(true)
                .await;
        }
        ["me", "autoself"] => {
            let uid = q.from.id.0 as i64;
            let a = me_assets(&ctx, uid).await;
            let mut target: Option<(i64, String, bool)> = None;
            for g in &a.owned {
                let on = growth_flag(&ctx, g.chat_id, "self_recommend").await;
                if !on {
                    target = Some((g.chat_id, g.chat_title.clone(), on));
                    break;
                }
            }
            if target.is_none() {
                if let Some(g) = a.owned.first() {
                    let on = growth_flag(&ctx, g.chat_id, "self_recommend").await;
                    target = Some((g.chat_id, g.chat_title.clone(), on));
                }
            }
            if let Some((cid, title, cur)) = target {
                let next = !cur;
                let ok = set_growth_flag(&ctx, cid, "self_recommend", next).await;
                let msg = if ok {
                    if next {
                        format!("✅ 已为「{}」开启自动自荐", title)
                    } else {
                        format!("已关闭「{}」的自动自荐", title)
                    }
                } else {
                    "自动自荐设置保存失败，请稍后重试。".to_string()
                };
                let _ = bot.answer_callback_query(q.id.clone()).text(msg).show_alert(true).await;
                let (text, kb) = render_me_growth(&ctx, uid).await;
                show_callback_page(&bot, &q, &text, kb).await;
            } else {
                let _ = bot
                    .answer_callback_query(q.id.clone())
                    .text("还没有可开启自动自荐的群组或频道，请先添加。")
                    .show_alert(true)
                    .await;
            }
        }
        // In-Bot Secondary Channel Aggregation Preview: p|peer_id|back_qid
        ["p", peer_id_str, back_qid] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if let Ok(peer_id) = peer_id_str.parse::<i64>() {
                if let Ok(card) = ctx.engine.build_peer_preview(peer_id).await {
                    let (html, kb) = render_peer_preview_card(&card, back_qid);
                    if let Some(message) = q.regular_message() {
                        let _ = bot
                            .edit_message_text(message.chat.id, message.id, html)
                            .parse_mode(ParseMode::Html)
                            .disable_link_preview(true)
                            .reply_markup(kb)
                            .await;
                    }
                }
            }
        }
        // 1:1 Internal Loop Swap (Group UV Earnings -> Ad Balance)
        ["w", "swap_all"] => {
            let user_id = q.from.id.0 as i64;
            let wallet = ctx.engine.storage.get_wallet(user_id).await.unwrap_or_default();
            if wallet.earning_balance_cents > 0 {
                if let Ok(updated) = ctx
                    .engine
                    .storage
                    .swap_earning_to_ad_balance(user_id, wallet.earning_balance_cents)
                    .await
                {
                    let _ = bot
                        .answer_callback_query(q.id.clone())
                        .await;
                    if let Some(message) = q.regular_message() {
                        let text = format!(
                            "✅ <b>1:1 免手续费兑换成功！</b>\n📢 当前广告推广金余额：<code>${:.2} USDT</code>\n🏆 剩余可提现群收益：<code>${:.2} USDT</code>",
                            updated.ad_balance_cents as f64 / 100.0,
                            updated.earning_balance_cents as f64 / 100.0
                        );
                        let _ = bot
                            .edit_message_text(message.chat.id, message.id, text)
                            .parse_mode(ParseMode::Html)
                            .await;
                    }
                    return Ok(());
                }
            }
            let _ = bot.answer_callback_query(q.id.clone()).await;
        }
        // Wallet custom amount: edit the current message into an amount prompt.
        ["w", "recharge", "custom"] => {
            if let Some(message) = q.regular_message() {
                if message.chat.is_group() || message.chat.is_supergroup() {
                    let _ = bot
                        .answer_callback_query(q.id.clone())
                        .text("请私聊机器人进行充值。")
                        .show_alert(true)
                        .await;
                    return Ok(());
                }
            }
            let Some(payment) = &ctx.payment else {
                let _ = bot
                    .answer_callback_query(q.id.clone())
                    .text("当前实例未配置在线支付。")
                    .show_alert(true)
                    .await;
                return Ok(());
            };
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if let Some(message) = q.regular_message() {
                let (min_usdt, max_usdt) = (
                    payment.settings().min_cents as f64 / 100.0,
                    payment.settings().max_cents as f64 / 100.0,
                );
                let prompt = format!(
                    "✏️ <b>请输入要充值的金额（USDT）</b>

直接发送数字即可，例如 <code>12.5</code> 或 <code>$20</code>。
范围：<code>${:.2} – ${:.2}</code>。
发送 /cancel 或点下方按钮取消。",
                    min_usdt, max_usdt
                );
                let markup = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
                    "取消充值",
                    "w|recharge|cancel",
                )]]);
                let mut prompt_id = None;
                let edited = bot
                    .edit_message_text(message.chat.id, message.id, prompt.clone())
                    .parse_mode(ParseMode::Html)
                    .reply_markup(markup.clone())
                    .await;
                if edited.is_ok() {
                    prompt_id = Some(message.id.0);
                } else {
                    let sent = bot
                        .send_message(message.chat.id, prompt)
                        .parse_mode(ParseMode::Html)
                        .reply_markup(markup)
                        .await;
                    if let Ok(sent) = sent {
                        prompt_id = Some(sent.id.0);
                    }
                }
                if let Some(id) = prompt_id {
                    ctx.recharge_prompts
                        .retain(|_, (_, at)| at.elapsed() < std::time::Duration::from_secs(600));
                    ctx.recharge_prompts
                        .insert(q.from.id.0 as i64, (id, std::time::Instant::now()));
                }
            }
        }

        // Cancel the custom recharge prompt: w|recharge|cancel
        ["w", "recharge", "cancel"] => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let user_id = q.from.id.0 as i64;
            if let Some((_, (prompt_id, _))) = ctx.recharge_prompts.remove(&user_id) {
                if let Some(message) = q.regular_message() {
                    let _ = bot
                        .edit_message_text(message.chat.id, MessageId(prompt_id), "已取消充值。")
                        .await;
                }
            }
        }
        // Wallet preset recharge buttons: w|recharge|<cents>
        ["w", "recharge", cents_str] => {
            if let Some(message) = q.regular_message() {
                if message.chat.is_group() || message.chat.is_supergroup() {
                    let _ = bot
                        .answer_callback_query(q.id.clone())
                        .text("请私聊机器人进行充值。")
                        .show_alert(true)
                        .await;
                    return Ok(());
                }
            }
            let Some(payment) = &ctx.payment else {
                let _ = bot
                    .answer_callback_query(q.id.clone())
                    .text("当前实例未配置在线支付。")
                    .show_alert(true)
                    .await;
                return Ok(());
            };
            let cents = cents_str.parse::<i64>().unwrap_or(0);
            let _ = bot.answer_callback_query(q.id.clone()).await;
            match payment.create_order(q.from.id.0 as i64, cents).await {
                Ok(order) => {
                    let url = order.payment_url.clone().unwrap_or_default();
                    if let Ok(parsed) = Url::parse(&url) {
                        let kb = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::url(
                            "💳 打开收银台",
                            parsed,
                        )]]);
                        if let Some(message) = q.regular_message() {
                            let _ = bot
                                .edit_message_text(
                                    message.chat.id,
                                    message.id,
                                    format!(
                                        "🧾 充值订单 <code>{}</code>\n金额 <code>${:.2}</code>\n支付成功后自动到账。",
                                        order.order_id,
                                        order.amount_cents as f64 / 100.0
                                    ),
                                )
                                .parse_mode(ParseMode::Html)
                                .reply_markup(kb)
                                .await;
                        }
                    }
                }
                Err(e) => {
                    let _ = bot
                        .answer_callback_query(q.id.clone())
                        .text(format!("创建订单失败：{e}"))
                        .show_alert(true)
                        .await;
                }
            }
        }
        // Group settings toggles
        ["g", action, chat_id_str] => {
            if let Ok(cid) = chat_id_str.parse::<i64>() {
                if !is_chat_admin(&bot, ChatId(cid), q.from.id.0 as i64).await {
                    let _ = bot
                        .answer_callback_query(q.id.clone())
                        .text("只有群主或管理员可以修改设置。")
                        .show_alert(true)
                        .await;
                    return Ok(());
                }
                let _ = bot.answer_callback_query(q.id.clone()).await;
                if let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(cid).await {
                    {
                        if *action == "srch" {
                            gs.search_enabled = !gs.search_enabled;
                        } else if *action == "trig" {
                            gs.trigger_mode = if gs.trigger_mode == "prefix" {
                                "all".to_string()
                            } else {
                                "prefix".to_string()
                            };
                        } else if *action == "idx" {
                            gs.allow_public_index = !gs.allow_public_index;
                        }
                        let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
                    }
                }
            }
        }
        // Page indicator ("2/5"): nothing to do.
        _ => {
            let _ = bot.answer_callback_query(q.id).await;
        }
    }
    Ok(())
}

async fn handle_inline_query(
    bot: TgBot,
    q: InlineQuery,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let query_str = q.query.trim();
    if query_str.is_empty() {
        // No query yet: offer a shortcut into the bot instead of an empty list.
        bot.answer_inline_query(q.id, Vec::<InlineQueryResult>::new())
            .button(InlineQueryResultsButton {
                text: "🐱 输入关键词搜索，或点此打开搜搜".into(),
                kind: InlineQueryResultsButtonKind::StartParameter("inline".into()),
            })
            .cache_time(300)
            .await?;
        return Ok(());
    }

    // `offset` is the page Telegram asks for when the user scrolls (next_offset below).
    let page: usize = q.offset.parse().unwrap_or(1).max(1);
    let req = SearchRequest {
        raw_query: query_str.to_string(),
        page,
        page_size: 20,
        tg_user_id: Some(q.from.id.0 as i64),
        bot_profile: ctx.endpoint.profile_mode,
        record_search_log: false,
        ..Default::default()
    };

    let Ok(resp) = ctx.engine.search(req).await else {
        return Ok(());
    };
    let token = query_token(query_str);
    let _ = ctx.engine.storage.put_query_token(&token, query_str).await;

    let articles: Vec<InlineQueryResult> = resp
        .hits
        .iter()
        .map(|hit| {
            let d = &hit.document;
            let title = clean_title(&d.title, &d.peer_title, 60);
            let mut desc = vec![d.peer_title.clone()];
            if let Some(dur) = d.media_meta.human_duration() {
                desc.push(dur);
            }
            if hit.impersonation_warning {
                desc.push("⚠️ 疑似高仿".into());
            }
            let desc = desc.join(" · ");
            let msg_html = format!(
                "{} <a href=\"{}\">{}</a>\n<i>{}</i>",
                d.doc_kind.icon(),
                escape_html(&d.url),
                escape_html(&title),
                escape_html(&desc)
            );
            // Stable ids (`d:<doc_id>`, max 64 bytes) let chosen_inline_result feedback
            // credit the right document and let Telegram cache results correctly.
            let id = if d.doc_id.len() <= 62 { format!("d:{}", d.doc_id) } else { format!("h:{}", query_token(&d.doc_id)) };
            let item = InlineQueryResultArticle::new(
                id,
                format!("{} {}", d.doc_kind.icon(), title),
                InputMessageContent::Text(
                    InputMessageContentText::new(msg_html).parse_mode(ParseMode::Html),
                ),
            )
            .description(desc);
            InlineQueryResult::Article(item)
        })
        .collect();

    let mut answer = bot
        .answer_inline_query(q.id, articles)
        // Results use the searcher's category affinity, so they are personal.
        .is_personal(true)
        .cache_time(60)
        .button(InlineQueryResultsButton {
            text: format!("在机器人里看「{}」的全部结果", truncate_chars(query_str, 12)),
            kind: InlineQueryResultsButtonKind::StartParameter(format!("q_{token}")),
        });
    if resp.has_next_page {
        answer = answer.next_offset((page + 1).to_string());
    }
    answer.await?;
    Ok(())
}

pub(crate) fn truncate_chars(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out
}

async fn send_recharge_order(
    bot: &TgBot,
    payment: &sousou_payments::PaymentService,
    chat_id: ChatId,
    user_id: i64,
    cents: i64,
    edit_message: Option<MessageId>,
) -> std::result::Result<(), teloxide::RequestError> {
    match payment.create_order(user_id, cents).await {
        Ok(order) => {
            let url = order.payment_url.clone().unwrap_or_default();
            let mut rows = Vec::new();
            if let Ok(parsed) = Url::parse(&url) {
                rows.push(vec![InlineKeyboardButton::url("💳 打开收银台", parsed)]);
            }
            let expires = order
                .expires_at
                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_else(|| "以收银台显示为准".to_string());
            let text = format!(
                "🧾 <b>支付订单已创建</b>\n订单号：<code>{}</code>\n金额：<code>${:.2}</code>\n到期：{}\n\n支付成功后会自动记入推广金余额，发 <code>/wallet</code> 查看。",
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
fn parse_recharge_amount(raw: &str) -> Option<i64> {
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
fn withdrawal_chain_for_address(addr: &str) -> Option<&'static str> {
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

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewButton {
    pub text: String,
    /// url | webapp | callback | inline | other
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewPage {
    pub text: String,
    pub rows: Vec<Vec<MenuPreviewButton>>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuRootPreview {
    pub text: String,
    pub fixed_rows: Vec<Vec<MenuPreviewButton>>,
    /// 聊天底部常驻菜单按钮文案（仅在配置了 https public_base_url 时存在）。
    pub menu_button: Option<String>,
}

fn preview_button(b: &InlineKeyboardButton) -> MenuPreviewButton {
    use teloxide::types::InlineKeyboardButtonKind as K;
    let (kind, url, callback) = match &b.kind {
        K::Url(u) => ("url".to_string(), Some(u.to_string()), None),
        K::WebApp(info) => ("webapp".to_string(), Some(info.url.to_string()), None),
        K::CallbackData(d) => ("callback".to_string(), None, Some(d.clone())),
        K::SwitchInlineQueryCurrentChat(_) => ("inline".to_string(), None, None),
        K::SwitchInlineQuery(_) => ("inline".to_string(), None, None),
        _ => ("other".to_string(), None, None),
    };
    MenuPreviewButton { text: b.text.clone(), kind, url, callback }
}

fn preview_rows(kb: InlineKeyboardMarkup) -> Vec<Vec<MenuPreviewButton>> {
    kb.inline_keyboard
        .iter()
        .map(|row| row.iter().map(preview_button).collect())
        .collect()
}

fn preview_bot_context(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
) -> BotRuntimeContext {
    BotRuntimeContext {
        endpoint: BotEndpointConfig {
            token: "preview".to_string(),
            username: username.to_string(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
        },
        engine,
        group_prefixes: vec![],
        public_base_url,
        withdraw_min_cents: 0,
        payment,
        recharge_prompts: Arc::new(dashmap::DashMap::new()),
        group_card_seen: Arc::new(dashmap::DashMap::new()),
        bot_id: 0,
    }
}

/// Admin preview: 真实渲染 Bot /start 页（实际欢迎语 + 固定入口行）。
pub async fn preview_menu_root(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    _uid: i64,
    _display_name: &str,
) -> MenuRootPreview {
    let has_https_base = public_base_url
        .as_deref()
        .is_some_and(|b| b.starts_with("https://"));
    let ctx = preview_bot_context(engine, payment, username, public_base_url);
    let text = root_welcome_text(&ctx).await;
    let rows = preview_rows(InlineKeyboardMarkup::new(start_fixed_rows(&ctx)));
    MenuRootPreview {
        text,
        fixed_rows: rows,
        menu_button: has_https_base.then(|| "🐾 刷热推".to_string()),
    }
}

/// Admin preview: 按 Bot 真实渲染路径生成指定菜单节点的文本与完整键盘（含内置页默认按钮）。
pub async fn preview_menu_node(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    node_id: i64,
) -> Option<MenuPreviewPage> {
    let ctx = preview_bot_context(engine, payment, username, public_base_url);
    let (text, kb) = render_menu_node(&ctx, uid, display_name, node_id).await?;
    Some(MenuPreviewPage { text, rows: preview_rows(kb) })
}
#[cfg(test)]
mod withdraw_tests {
    use super::withdrawal_chain_for_address;

    #[test]
    fn detects_payout_chains() {
        assert_eq!(withdrawal_chain_for_address("TXYZopYRdj2D9XRtbG411XZZ3kM5VkAeBf"), Some("TRC20"));
        assert_eq!(withdrawal_chain_for_address("EQD4FPq-PRDieyQKkizFTRtSDyucUIqrj0v_zXJmqaDp6_0t"), Some("TON"));
        assert_eq!(
            withdrawal_chain_for_address("0:83dfd552e63729b472fcbcc8c45ebcc6691702558b68ec7527e1ba403a0f31a8"),
            Some("TON")
        );
        assert_eq!(withdrawal_chain_for_address("0xabc"), None);
        assert_eq!(withdrawal_chain_for_address("TOOSHORT"), None);
    }
}

#[cfg(test)]
mod recharge_tests {
    use super::parse_recharge_amount;

    #[test]
    fn parses_custom_recharge_amounts() {
        assert_eq!(parse_recharge_amount("12.5"), Some(1250));
        assert_eq!(parse_recharge_amount("$20"), Some(2000));
        assert_eq!(parse_recharge_amount("20 USDT"), Some(2000));
        assert_eq!(parse_recharge_amount("20usdt"), Some(2000));
        assert_eq!(parse_recharge_amount("1,000.5"), Some(100050));
        assert_eq!(parse_recharge_amount("0"), None);
        assert_eq!(parse_recharge_amount("-5"), None);
        assert_eq!(parse_recharge_amount("abc"), None);
    }
}

#[cfg(test)]
mod hot_page_tests {
    use super::*;
    use sousou_index::SearchEngine;
    use sousou_storage::MemoryStorage;
    use std::sync::Arc;

    async fn test_ctx() -> BotRuntimeContext {
        let storage = Arc::new(MemoryStorage::new());
        let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
        for _ in 0..3 {
            storage
                .record_search_log(None, None, "test_bot", "星际穿越", "all", 1, 10, "private")
                .await
                .unwrap();
        }
        BotRuntimeContext {
            endpoint: BotEndpointConfig {
                token: "t".into(),
                username: "test_bot".into(),
                profile_mode: BotProfileMode::FullAccess,
                companion_bot_username: None,
            },
            engine,
            group_prefixes: vec![],
            public_base_url: None,
            withdraw_min_cents: 0,
            payment: None,
            recharge_prompts: Arc::new(dashmap::DashMap::new()),
            group_card_seen: Arc::new(dashmap::DashMap::new()),
            bot_id: 0,
        }
    }

    #[tokio::test]
    async fn me_chain_pages_render_with_buttons() {
        let ctx = test_ctx().await;
        // 静态导航键盘已迁入菜单树：渲染器只产出动态按钮行
        let (overview, kb) = render_me_overview(&ctx, 42, "测试用户").await;
        assert!(overview.contains("我的"));
        assert!(kb.inline_keyboard.is_empty(), "overview static keyboard must be tree-driven");

        let (marketing, mkb) = render_me_marketing(&ctx, 42).await;
        assert!(marketing.contains("营销余额"));
        assert!(mkb.inline_keyboard.is_empty(), "marketing static keyboard must be tree-driven");

        let (recharge, kb) = render_me_recharge("me|overview");
        assert!(recharge.contains("请选择存款方式"));
        assert!(kb.inline_keyboard.is_empty(), "recharge static keyboard must be tree-driven");

        let (usdt, kb) = render_me_usdt(&ctx);
        assert!(usdt.contains("未配置在线支付") || usdt.contains("USDT"));
        assert!(kb.inline_keyboard.is_empty(), "no payment configured => no amount buttons");

        let (invite, kb) = render_me_invite(&ctx, 42, "menu|me").await;
        assert!(invite.contains("start=a_42"), "{invite}");
        assert_eq!(kb.inline_keyboard.len(), 1, "invite keeps only dynamic share row");
        assert!(kb.inline_keyboard.iter().any(|row| row.iter().any(|b| b.text.contains("电报分享"))));

        let (growth, kb) = render_me_growth(&ctx, 42).await;
        assert!(growth.contains("搜搜增长台"));
        assert!(growth.contains("经营诊断"));
        assert_eq!(kb.inline_keyboard.len(), 1, "growth keeps only dynamic autoself row");

        let (report, kb) = render_me_report(&ctx, 42).await;
        assert!(report.contains("增长报表"));
        assert_eq!(kb.inline_keyboard.len(), 1, "report keeps only weekly toggle row");
        assert!(kb.inline_keyboard.iter().any(|row| row.iter().any(|b| b.text == "🔕 关闭群周报")));

        let (recall, _) = render_me_recall(&ctx, 42).await;
        assert!(recall.contains("召回提醒"));

        let (assets, kb) = render_me_assets(&ctx, 42, "channel").await;
        assert!(assets.contains("频道管理"));
        assert!(kb.inline_keyboard.is_empty(), "assets add-button is tree action");
    }

    #[tokio::test]
    async fn growth_flags_round_trip_in_settings() {
        let ctx = test_ctx().await;
        assert!(!growth_flag(&ctx, 777, "self_recommend").await);
        assert!(set_growth_flag(&ctx, 777, "self_recommend", true).await);
        assert!(growth_flag(&ctx, 777, "self_recommend").await);
        assert_eq!(
            growth_state(&ctx, 777)
                .await
                .get("self_recommend_interval_days")
                .and_then(|v| v.as_i64()),
            Some(1)
        );
        assert!(set_growth_flag(&ctx, 777, "mutual_push", true).await);
        assert!(growth_flag(&ctx, 777, "mutual_push").await);
        assert!(set_growth_flag(&ctx, 777, "self_recommend", false).await);
        assert!(!growth_flag(&ctx, 777, "self_recommend").await);
    }

    #[tokio::test]
    async fn help_and_earn_pages_render_with_buttons() {
        let ctx = test_ctx().await;
        let (help, kb) = render_help_home(&ctx).await;
        assert!(help.contains("使用帮助"));
        assert!(help.contains("@test_bot"));
        assert!(kb.inline_keyboard.is_empty(), "help static keyboard must be tree-driven");

        let (search, kb) = render_help_search(&ctx);
        assert!(search.contains("怎么使用 搜搜 搜索"));
        assert!(kb.inline_keyboard.is_empty());
        let (index, kb) = render_help_index(&ctx);
        assert!(index.contains("怎么收录群组或频道"));
        assert!(kb.inline_keyboard.is_empty());
        let (cmds, kb) = render_help_commands();
        assert!(cmds.contains("/config"));
        assert!(kb.inline_keyboard.is_empty());

        let (earn, ekb) = render_earn_home(&ctx, 42).await;
        assert!(earn.contains("一起赚奖励"));
        assert_eq!(ekb.inline_keyboard.len(), 1, "earn keeps only dynamic share row");

        let (badge, kb) = render_earn_badge();
        assert!(badge.contains("昵称新手推广奖励"));
        assert_eq!(kb.inline_keyboard.len(), 1, "badge keeps only claim row");
        let (bio, kb) = render_earn_bio();
        assert!(bio.contains("个人简介推广奖励"));
        assert_eq!(kb.inline_keyboard.len(), 1, "bio keeps only claim row");
    }

    #[tokio::test]
    async fn hot_page_has_five_window_buttons_and_defaults_to_three_days() {
        let ctx = test_ctx().await;
        let (text, kb) = render_hot_page(&ctx, HotWindow::DEFAULT).await;
        assert!(text.contains("热搜榜 · 近三天"), "{text}");
        assert!(text.contains("星际穿越"), "{text}");
        let row0 = &kb.inline_keyboard[0];
        assert_eq!(row0.len(), 5);
        let labels: Vec<&str> = row0.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["今天", "近三天✓", "近七天", "近一月", "近三月"]);
        assert_eq!(
            row0[1].kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData("menu|hot|3d".into())
        );
        // keyword deep-link button + back button are present
        assert!(kb
            .inline_keyboard
            .iter()
            .any(|row| row.iter().any(|b| b.text.contains("星际穿越"))));
        assert!(kb
            .inline_keyboard
            .last()
            .unwrap()
            .iter()
            .any(|b| b.text == "🔙 返回菜单"));
    }

    #[tokio::test]
    async fn discover_page_lists_category_buttons_three_per_row() {
        let ctx = test_ctx().await;
        let (text, kb) = render_discover_categories(&ctx).await;
        assert!(text.contains("发现领域"), "{text}");
        assert_eq!(kb.inline_keyboard.len(), 10); // 27 / 3 = 9 rows + back row
        let first: Vec<&str> = kb.inline_keyboard[0]
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(first, vec!["🔍 同城交友", "🔞 成人内容", "🧩 兴趣社区"]);
        assert_eq!(
            kb.inline_keyboard[0][0].kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData("menu|discover|0".into())
        );
        assert!(kb
            .inline_keyboard
            .last()
            .unwrap()
            .iter()
            .any(|b| b.text == "🔙 返回"));
    }

    #[tokio::test]
    async fn discover_category_expands_keyword_buttons_then_search() {
        let ctx = test_ctx().await;
        let (text, kb) = render_discover_keywords(&ctx, Some(0)).await;
        assert!(text.contains("同城交友"), "{text}");
        assert!(text.contains("点击关键词即可搜索"), "{text}");
        let first: Vec<&str> = kb.inline_keyboard[0]
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(first, vec!["同城交友", "同城群", "附近交友"]);
        // 关键词按钮是 /start q_<token> 深链，点它才真正搜索。
        match &kb.inline_keyboard[0][0].kind {
            teloxide::types::InlineKeyboardButtonKind::Url(url) => {
                assert!(url.as_str().contains("start=q_"), "{url}");
            }
            other => panic!("expected url button, got {other:?}"),
        }
        let last = kb.inline_keyboard.last().unwrap();
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].text, "🔙 返回");
    }

    #[tokio::test]
    async fn discover_page_has_no_builtin_fallback_when_categories_are_deleted() {
        let ctx = test_ctx().await;
        for c in ctx.engine.storage.list_hot_categories().await.unwrap() {
            ctx.engine.storage.delete_hot_category(&c.slug).await.unwrap();
        }
        let (text, kb) = render_discover_categories(&ctx).await;
        assert!(text.contains("暂无分类"), "{text}");
        assert_eq!(kb.inline_keyboard.len(), 1);
        assert_eq!(kb.inline_keyboard[0][0].text, "🔙 返回");
    }

    #[tokio::test]
    async fn managed_hot_words_are_merged_and_disabled_words_dropped() {
        let ctx = test_ctx().await;
        ctx.engine
            .storage
            .upsert_hot_keyword_meta(&HotKeywordMeta {
                keyword: "运营热词".to_string(),
                category_id: None,
                enabled: true,
                sort: 10,
            })
            .await
            .unwrap();
        ctx.engine
            .storage
            .upsert_hot_keyword_meta(&HotKeywordMeta {
                keyword: "隐藏热词".to_string(),
                category_id: None,
                enabled: false,
                sort: 20,
            })
            .await
            .unwrap();
        let (text, _) = render_hot_page(&ctx, HotWindow::ThreeDays).await;
        assert!(text.contains("运营热词"), "{text}");
        assert!(!text.contains("隐藏热词"), "{text}");
        let first = text.lines().find(|l| l.starts_with("1.")).unwrap_or("");
        assert!(first.contains("运营热词"), "{first}");
    }

    #[tokio::test]
    async fn hot_page_yesterday_window_is_empty_for_fresh_searches() {
        let ctx = test_ctx().await;
        let (text, _) = render_hot_page(&ctx, HotWindow::Yesterday).await;
        assert!(text.contains("热搜榜 · 昨天"), "{text}");
        assert!(!text.contains("星际穿越"), "{text}");
    }

    #[tokio::test]
    async fn rank_overview_lists_four_named_boards() {
        let ctx = test_ctx().await;
        let (text, kb) = render_rank_overview(&ctx).await;
        assert!(text.contains("🏆 排行榜"), "{text}");
        for name in ["⭐ 新秀榜", "📣 频道榜", "👥 群组榜", "🎉 内容榜"] {
            assert!(text.contains(name), "missing {name}: {text}");
        }
        assert!(!text.contains("群频道榜"), "{text}");
        assert!(!text.contains("视频榜"), "{text}");
        let callbacks: Vec<String> = kb
            .inline_keyboard
            .iter()
            .flatten()
            .filter_map(|b| match &b.kind {
                teloxide::types::InlineKeyboardButtonKind::CallbackData(d) => Some(d.clone()),
                _ => None,
            })
            .collect();
        for board in ["rank|newcomer", "rank|channel", "rank|group", "rank|video"] {
            assert!(callbacks.iter().any(|c| c == board), "missing {board}: {callbacks:?}");
        }
    }

    #[tokio::test]
    async fn default_menu_is_data_driven_and_supports_ranking_board_items() {
        let ctx = test_ctx().await;
        let rows = configured_menu_rows(&ctx).await;
        let labels: Vec<String> = rows.iter().flatten().map(|b| b.text.clone()).collect();
        for expected in ["🔥 热搜", "🧭 发现", "🏆 排行榜", "👤 我的", "🤝 帮助", "🎁 赚钱"] {
            assert!(labels.iter().any(|l| l == expected), "missing {expected}: {labels:?}");
        }
        let board_item = ctx
            .engine
            .storage
            .upsert_menu_item(&MenuItem {
                id: 0,
                parent_id: None,
                slot: 4,
                sort: 10,
                label: "频道榜".into(),
                icon: "📣".into(),
                body_text: String::new(),
                kind: "ranking_board".into(),
                payload: serde_json::json!({"board": "channel"}),
                visibility: "all".into(),
                enabled: true,
            })
            .await
            .unwrap();
        assert!(board_item.id > 0);
        let rows = configured_menu_rows(&ctx).await;
        let has_direct = rows.iter().flatten().any(|b| {
            b.text == "📣 频道榜"
                && matches!(
                    &b.kind,
                    teloxide::types::InlineKeyboardButtonKind::CallbackData(d) if d == "rank|channel"
                )
        });
        assert!(has_direct, "ranking_board item should route to rank|channel");
    }

    #[tokio::test]
    async fn menu_tree_renders_nested_submenus_and_builtin_children() {
        let ctx = test_ctx().await;
        let all = ctx.engine.storage.list_menu_items().await.unwrap();
        let me = all
            .iter()
            .find(|m| m.parent_id.is_none() && m.payload.get("page").and_then(|v| v.as_str()) == Some("me_overview"))
            .expect("me root node")
            .clone();
        let (text, kb) = render_menu_node(&ctx, 42, "测试用户", me.id)
            .await
            .expect("render me tree node");
        assert!(text.contains("我的"), "{text}");
        assert!(
            kb.inline_keyboard.iter().flatten().any(|b| b.text == "📈 营销中心"),
            "missing marketing child: {kb:?}"
        );

        let marketing = all
            .iter()
            .find(|m| {
                m.parent_id == Some(me.id)
                    && m.payload.get("page").and_then(|v| v.as_str()) == Some("me_marketing")
            })
            .expect("marketing node")
            .clone();
        let (mtext, mkb) = render_menu_node(&ctx, 42, "测试用户", marketing.id)
            .await
            .expect("render marketing");
        assert!(mtext.contains("营销中心"), "{mtext}");
        let mlabels: Vec<String> = mkb.inline_keyboard.iter().flatten().map(|b| b.text.clone()).collect();
        assert!(mlabels.iter().any(|l| l == "🥇 关键词排名广告"), "{mlabels:?}");
        assert!(mlabels.iter().any(|l| l == "🔙 返回"), "{mlabels:?}");

        // 自定义多层节点：正文 + 子按钮 + 返回父节点
        let sub = ctx
            .engine
            .storage
            .upsert_menu_item(&MenuItem {
                id: 0,
                parent_id: Some(me.id),
                slot: 9,
                sort: 10,
                label: "自定义子菜单".into(),
                icon: "🧪".into(),
                body_text: "<b>自定义正文</b>".into(),
                kind: "submenu".into(),
                payload: serde_json::json!({}),
                visibility: "all".into(),
                enabled: true,
            })
            .await
            .unwrap();
        let child = ctx
            .engine
            .storage
            .upsert_menu_item(&MenuItem {
                id: 0,
                parent_id: Some(sub.id),
                slot: 0,
                sort: 10,
                label: "子按钮".into(),
                icon: "👉".into(),
                body_text: String::new(),
                kind: "submenu".into(),
                payload: serde_json::json!({}),
                visibility: "all".into(),
                enabled: true,
            })
            .await
            .unwrap();
        let (stext, skb) = render_menu_node(&ctx, 42, "测试用户", sub.id).await.unwrap();
        assert!(stext.contains("自定义正文"), "{stext}");
        assert!(skb.inline_keyboard.iter().flatten().any(|b| b.text == "👉 子按钮"), "{skb:?}");
        let (_ctext, ckb) = render_menu_node(&ctx, 42, "测试用户", child.id).await.unwrap();
        let back = ckb
            .inline_keyboard
            .iter()
            .flatten()
            .find(|b| b.text == "🔙 返回")
            .expect("child back button");
        assert!(matches!(
            &back.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d) if d == &format!("menu|node|{}", sub.id)
        ));

        // 旧入口（menu|me / me|overview）走树节点，展示可编排的「我的」按钮
        let (tree_text, tree_kb) = try_render_tree_page(&ctx, 42, "测试用户", "me_overview")
            .await
            .expect("tree me overview");
        assert!(tree_text.contains("我的"), "{tree_text}");
        assert!(
            tree_kb.inline_keyboard.iter().flatten().any(|b| b.text == "📈 营销中心"),
            "{tree_kb:?}"
        );

        // 删除父节点时级联删除子节点
        assert!(ctx.engine.storage.delete_menu_item(sub.id).await.unwrap());
        let left = ctx.engine.storage.list_menu_items().await.unwrap();
        assert!(left.iter().all(|m| m.id != sub.id && m.id != child.id));
    }

    #[tokio::test]
    async fn menu_click_modes_route_new_message_url_and_text_override() {
        let ctx = test_ctx().await;
        let mut node = MenuItem {
            id: 77,
            parent_id: None,
            slot: 0,
            sort: 10,
            label: "热搜".into(),
            icon: "🔥".into(),
            body_text: String::new(),
            kind: "hot_keywords".into(),
            payload: serde_json::json!({}),
            visibility: "all".into(),
            enabled: true,
        };
        let inline_btn = menu_item_button(&ctx, &node).unwrap();
        assert!(matches!(
            &inline_btn.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d) if d == "menu|hot"
        ));
        node.payload = serde_json::json!({"mode": "new_message"});
        let new_btn = menu_item_button(&ctx, &node).unwrap();
        assert!(matches!(
            &new_btn.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d) if d == "menu|node|77"
        ));

        let mut link_node = node.clone();
        link_node.id = 78;
        link_node.kind = "url".into();
        link_node.payload = serde_json::json!({"url": "https://example.com/a"});
        let link_btn = menu_item_button(&ctx, &link_node).unwrap();
        assert!(matches!(link_btn.kind, teloxide::types::InlineKeyboardButtonKind::Url(_)));

        let all = ctx.engine.storage.list_menu_items().await.unwrap();
        let me = all
            .iter()
            .find(|m| m.parent_id.is_none() && m.payload.get("page").and_then(|v| v.as_str()) == Some("me_overview"))
            .cloned()
            .unwrap();
        let updated = ctx
            .engine
            .storage
            .upsert_menu_item(&MenuItem {
                body_text: "<b>自定义我的正文</b>".into(),
                ..me
            })
            .await
            .unwrap();
        let (text, _kb) = render_menu_node(&ctx, 42, "测试用户", updated.id).await.unwrap();
        assert!(text.contains("自定义我的正文"), "{text}");
    }
}
#[cfg(test)]
mod rank_render_tests {
    use super::*;
    use serde_json::json;

    fn def(key: &str) -> RankingDef {
        RankingDef {
            key: key.into(),
            title: format!("{key}榜"),
            metric: "manual".into(),
            filter: json!({}),
            limit_n: 20,
            enabled: true,
        }
    }

    #[test]
    fn rank_item_sub_formats_peer_and_video() {
        let peer = json!({"username": "web3_alpha_cn", "member_count": 46800, "grade": "A"});
        assert_eq!(rank_item_sub(&peer, "channel"), "@web3_alpha_cn · 46800 人 · 评级 A");
        let video = json!({"source_peer_title": "蓝光原盘", "views": 68400});
        assert_eq!(rank_item_sub(&video, "video"), "来源 蓝光原盘 · 68400 次观看");
    }

    #[test]
    fn ordered_ranking_defs_follow_contract_order() {
        let defs = vec![def("video"), def("group"), def("channel"), def("newcomer")];
        let ordered = ordered_ranking_defs(&defs);
        let keys: Vec<&str> = ordered.iter().map(|d| d.key.as_str()).collect();
        assert_eq!(keys, vec!["newcomer", "channel", "group", "video"]);
    }

    #[test]
    fn ordered_ranking_defs_drops_legacy_and_unknown_defs() {
        let defs = vec![
            def("video"),
            def("most_active_group"),
            def("group"),
            def("channel"),
            def("newcomer"),
        ];
        let keys: Vec<String> = ordered_ranking_defs(&defs).into_iter().map(|d| d.key).collect();
        assert_eq!(keys, vec!["newcomer", "channel", "group", "video"]);
    }

    #[test]
    fn search_text_units_count_fullwidth_as_two() {
        assert_eq!(search_text_units("abc 123"), 7);
        assert_eq!(search_text_units("中文"), 4);
        assert_eq!(search_text_units("a中"), 3);
    }
}




