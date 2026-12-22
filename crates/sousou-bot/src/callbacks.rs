//! Bot 回调分发器：只认新协议前缀，不再解析 maotan 的 `me| / earn| / help| / menu| / rank|` 命名空间。
//!
//! - `m:<menu_hash>:<node_id>`：菜单树节点（版本化）
//! - `a:<capability_id>[:args...]`：能力动作
//! - `s:<qid>:...`：搜索会话分页（兼容旧 `s|` 已发出的消息）
//! - `g:<chat_id>:<action>`：群管设置开关

use crate::handlers::{is_chat_admin, BotRuntimeContext, TgBot};
use crate::input::{InputKind, PendingInput, INPUT_TTL};
use crate::menu::{
    menu_hash, menu_node_opens_new_message, render_menu_node, start_page, try_render_tree_page,
};
use crate::page_view::PageView;
use crate::pages::{
    claim_promo_reward, me_assets, render_discover_categories, render_discover_keywords,
    render_earn_badge, render_earn_bio, render_earn_follow, render_earn_home, render_help_admin,
    render_help_announce, render_help_commands, render_help_growth, render_help_home,
    render_group_config_page, render_help_index, render_help_search, render_hot_page, render_me_assets, render_me_bills,
    render_me_growth, render_me_invite, render_me_marketing, render_me_overview, render_me_recharge,
    render_ad_order_page, render_ad_order_recharge,
    render_keyword_ad_home, render_keyword_rank_expiring, render_keyword_rank_hot,
    render_keyword_rank_page, render_keyword_rank_quote, render_keyword_rank_reminder, render_me_recall, render_me_report,
    render_me_usdt, render_me_usdt_for_order, render_rank_board, render_rank_overview,
    render_wallet_withdraw, set_growth_flag, show_callback_page, tg_display_name,
    weekly_report_enabled, growth_flag,
};
use crate::render::{build_search_tracked_links, render_peer_preview_card, render_search_page, PageContext};
use crate::render_frame::{actor_from_callback, page_parts_tracked, trace_from_callback_data};
use chrono::Utc;
use sousou_core::*;
use teloxide::prelude::*;
use teloxide::sugar::request::RequestLinkPreviewExt;
use teloxide::types::{
    CallbackQuery, ChatId, InlineKeyboardButton, InlineKeyboardMarkup, MessageId, ParseMode,
};
use tracing::warn;

async fn show_page(bot: &TgBot, q: &CallbackQuery, ctx: &BotRuntimeContext, page: PageView) {
    let actor = actor_from_callback(q, ctx);
    let trace = trace_from_callback_data(q.data.as_deref());
    let (text, kb) = page_parts_tracked(ctx, &actor, actor.entry_kind, &trace, page).await;
    show_callback_page(bot, q, &text, kb).await;
}

async fn alert(bot: &TgBot, q: &CallbackQuery, text: impl Into<String>) {
    let _ = bot
        .answer_callback_query(q.id.clone())
        .text(text.into())
        .show_alert(true)
        .await;
}

/// `m:<hash>:<node>`；hash 与 node 缺一不可。
fn parse_menu(rest: &str) -> Option<(&str, i64)> {
    let mut it = rest.splitn(2, ':');
    let hash = it.next().filter(|h| !h.is_empty())?;
    let node_id = it.next()?.parse::<i64>().ok()?;
    Some((hash, node_id))
}

/// `a:<capability>[:args...]`；capability 不允许为空。
fn parse_action(rest: &str) -> (&str, Vec<&str>) {
    let mut it = rest.split(':');
    let capability = it.next().unwrap_or_default();
    (capability, it.collect())
}

pub(crate) async fn handle_callback(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = crate::handlers::live_ctx(ctx);
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        let _ = bot.answer_callback_query(q.id).await;
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    // 封禁拦截：回调入口统一闸门。
    if let Ok(Some(ban)) = ctx.engine.storage.get_user_ban(q.from.id.0 as i64).await {
        let _ = bot
            .answer_callback_query(q.id.clone())
            .text(format!("⛔ 你的账号已被限制：{}", if ban.reason.is_empty() { "违反平台规则" } else { ban.reason.as_str() }))
            .show_alert(true)
            .await;
        return Ok(());
    }
    // 用户展示资料缓存（昵称 / @username）：回调同样顺手刷新。
    {
        let u = &q.from;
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
    let Some(data) = q.data.clone() else {
        return Ok(());
    };
    if let Some(rest) = data.strip_prefix("m:") {
        return handle_menu(bot, q, ctx, rest).await;
    }
    if let Some(rest) = data.strip_prefix("a:") {
        return handle_action(bot, q, ctx, rest).await;
    }
    if data.starts_with("s:") || data.starts_with("s|") {
        return handle_search(bot, q, ctx, &data).await;
    }
    if let Some(rest) = data.strip_prefix("g:") {
        return handle_group(bot, q, ctx, rest).await;
    }
    if let Some(token_str) = data.strip_prefix("t:") {
        return handle_traffic_token_callback(bot, q, ctx, token_str).await;
    }
    let _ = bot.answer_callback_query(q.id).await;
    Ok(())
}

/// 统一 token 回调：当前承载 `group_verify`；其他 purpose 记为真实 actor 的 `click`。
async fn handle_traffic_token_callback(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
    token_str: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let actor = actor_from_callback(&q, &ctx);
    let Some(token) = ctx.engine.storage.get_traffic_token(token_str).await.ok().flatten() else {
        alert(&bot, &q, "验证已失效，请重新获取验证按钮。").await;
        return Ok(());
    };
    match token.purpose_enum() {
        Some(TrafficPurpose::GroupVerify) => {
            match crate::group_modules::complete_group_verify(&bot, &ctx, &token, &actor, "callback").await {
                Ok(true) => {
                    let _ = bot
                        .answer_callback_query(q.id)
                        .text("✅ 验证成功，欢迎加入！")
                        .show_alert(true)
                        .await;
                }
                Ok(false) => {
                    alert(&bot, &q, "这枚验证按钮无效、已过期，或你尚未加入目标群组。").await;
                }
                Err(e) => {
                    warn!("group verify callback failed: {e}");
                    alert(&bot, &q, "验证失败，请稍后重试。").await;
                }
            }
        }
        Some(_) => {
            let trace = TrafficRef::from_token(&token);
            let event = TrafficEvent::new(TRAFFIC_EVENT_CLICK, &actor, &trace)
                .with_attribution(AttributionLevel::Direct)
                .with_surface("token_callback")
                .with_target(&token.target_kind, token.target_ref.clone(), token.target_url.clone());
            let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
            let _ = bot.answer_callback_query(q.id).await;
        }
        None => {
            alert(&bot, &q, "未知令牌。").await;
        }
    }
    Ok(())
}

async fn handle_menu(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
    rest: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let Some((hash, node_id)) = parse_menu(rest) else {
        let _ = bot.answer_callback_query(q.id).await;
        return Ok(());
    };
    let all = ctx.engine.storage.list_menu_items().await.unwrap_or_default();
    if menu_hash(&all) != hash {
        let _ = bot
            .answer_callback_query(q.id.clone())
            .text("菜单已更新，正在为你刷新…")
            .await;
        show_page(&bot, &q, &ctx, start_page(&ctx).await).await;
        return Ok(());
    }
    let uid = q.from.id.0 as i64;
    let name = tg_display_name(&q.from);
    let open_new = node_id != 0 && menu_node_opens_new_message(&ctx, node_id).await;
    match render_menu_node(&ctx, uid, &name, node_id).await {
        Some(page) => {
            let actor = actor_from_callback(&q, &ctx);
            let trace = trace_from_callback_data(q.data.as_deref());
            let (text, kb) = page_parts_tracked(&ctx, &actor, actor.entry_kind, &trace, page).await;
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
            let _ = bot
                .answer_callback_query(q.id)
                .text("该菜单已下线，请重新打开 /start。")
                .await;
        }
    }
    Ok(())
}

async fn handle_action(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
    rest: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let (capability, args) = parse_action(rest);
    let uid = q.from.id.0 as i64;
    let name = tg_display_name(&q.from);

    match capability {
        "nav.start" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, start_page(&ctx).await).await;
        }
        "nav.soon" => {
            let label = args.first().copied().unwrap_or("该功能");
            alert(&bot, &q, format!("{label}暂不可用，请稍后重试")).await;
        }
        "hot.window" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let window = args
                .first()
                .and_then(|s| HotWindow::from_code(s))
                .unwrap_or(HotWindow::DEFAULT);
            show_page(&bot, &q, &ctx, render_hot_page(&ctx, window).await).await;
        }
        "discover.categories" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = if args.first().copied() == Some("r") {
                let round = args.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                render_discover_categories(&ctx, uid, round).await
            } else if let Some(idx) = args.first().and_then(|s| s.parse::<usize>().ok()) {
                render_discover_keywords(&ctx, uid, Some(idx)).await
            } else {
                render_discover_categories(&ctx, uid, 0).await
            };
            show_page(&bot, &q, &ctx, page).await;
        }
        "discover.feedback" => {
            // 发现页「不感兴趣」：写统一 traffic_events（后续发现页按主体过滤），再按当前轮次重绘。
            let Some(peer_id) = args.get(1).and_then(|s| s.parse::<i64>().ok()) else {
                let _ = bot.answer_callback_query(q.id.clone()).await;
                return Ok(());
            };
            let round = args.first().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            if !ctx.preview {
                let actor = actor_from_callback(&q, &ctx);
                let event =
                    TrafficEvent::new(TRAFFIC_EVENT_NOT_INTERESTED, &actor, &TrafficRef::default())
                        .with_attribution(AttributionLevel::Direct)
                        .with_surface("bot_discovery_feedback")
                        .with_target("peer", peer_id.to_string(), "");
                let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
            }
            let _ = bot
                .answer_callback_query(q.id.clone())
                .text("已减少此类推荐")
                .await;
            let page = render_discover_categories(&ctx, uid, round).await;
            show_page(&bot, &q, &ctx, page).await;
        }
        "ranking.overview" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, render_rank_overview(&ctx).await).await;
        }
        "ranking.board" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            // board:sub:sort:minor:page（旧消息仅 board 也兼容，由解析器补默认值）。
            let raw = args.join(":");
            let raw = if raw.is_empty() { "newcomer".to_string() } else { raw };
            show_page(&bot, &q, &ctx, render_rank_board(&ctx, &raw).await).await;
        }
        "me.overview" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_overview").await {
                Some(v) => v,
                None => render_me_overview(&ctx, uid, &name).await,
            };
            show_page(&bot, &q, &ctx, page).await;
        }
        "me.marketing" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_marketing").await {
                Some(v) => v,
                None => render_me_marketing(&ctx, uid).await,
            };
            show_page(&bot, &q, &ctx, page).await;
        }
        "me.billing" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, render_me_bills(&ctx, uid).await).await;
        }
        "me.recharge" => {
            let sub = args.first().copied().unwrap_or("root");
            let order_id = args.get(1).and_then(|s| s.parse::<i64>().ok());
            match sub {
                "usdt" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    let page = match order_id {
                        Some(id) => render_me_usdt_for_order(&ctx, id),
                        None => render_me_usdt(&ctx),
                    };
                    show_page(&bot, &q, &ctx, page).await;
                }
                "okpay" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    if let Some(page) = crate::capabilities::planned_page("me.recharge.okpay") {
                        show_page(&bot, &q, &ctx, page).await;
                    }
                }
                "custom" => {
                    recharge_custom_prompt(&bot, &q, &ctx, order_id).await?;
                }
                "cancel" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    crate::handlers::set_recharge_return_order(&ctx, uid, None).await;
                    if let Some(input) = ctx.inputs.take(uid) {
                        if let Some(message) = q.regular_message() {
                            let _ = bot
                                .edit_message_text(message.chat.id, MessageId(input.prompt_id), "已取消充值。")
                                .await;
                        }
                    }
                }
                digits if digits.parse::<i64>().is_ok() => {
                    recharge_preset(&bot, &q, &ctx, digits.parse::<i64>().unwrap_or(0), order_id).await?;
                }
                "marketing" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    let page = match try_render_tree_page(&ctx, uid, &name, "me_recharge").await {
                        Some(v) => v,
                        None => render_me_recharge("a:me.marketing"),
                    };
                    show_page(&bot, &q, &ctx, page).await;
                }
                _ => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    let page = match try_render_tree_page(&ctx, uid, &name, "me_recharge").await {
                        Some(v) => v,
                        None => render_me_recharge("a:me.overview"),
                    };
                    show_page(&bot, &q, &ctx, page).await;
                }
            }
        }
        "me.invite" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_invite").await {
                Some(v) => v,
                None => render_me_invite(&ctx, uid, "a:me.overview").await,
            };
            show_page(&bot, &q, &ctx, page).await;
        }
        "me.growth" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_growth").await {
                Some(v) => v,
                None => render_me_growth(&ctx, uid).await,
            };
            show_page(&bot, &q, &ctx, page).await;
        }
        "me.report" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if args.first().copied() == Some("weekly") {
                let current = weekly_report_enabled(&ctx, uid).await;
                let key = format!("weekly_report:{}", uid);
                let _ = ctx
                    .engine
                    .storage
                    .put_setting(&key, &serde_json::json!(!current))
                    .await;
            }
            show_page(&bot, &q, &ctx, render_me_report(&ctx, uid).await).await;
        }
        "me.recall" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, render_me_recall(&ctx, uid).await).await;
        }
        "me.assets" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let kind = args.first().copied().unwrap_or("group");
            show_page(&bot, &q, &ctx, render_me_assets(&ctx, uid, kind).await).await;
        }
        "growth.auto_self" => {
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
                show_page(&bot, &q, &ctx, render_me_growth(&ctx, uid).await).await;
            } else {
                alert(&bot, &q, "还没有可开启自动自荐的群组或频道，请先添加。").await;
            }
        }
        "earn.home" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "earn").await {
                Some(v) => v,
                None => render_earn_home(&ctx, uid).await,
            };
            show_page(&bot, &q, &ctx, page).await;
        }
        "earn.invite" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_invite").await {
                Some(v) => v,
                None => render_me_invite(&ctx, uid, "a:earn.home").await,
            };
            show_page(&bot, &q, &ctx, page).await;
        }
        "earn.badge" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if args.first().copied() == Some("claim") {
                let msg = claim_promo_reward(&bot, &ctx, uid, "badge").await;
                alert(&bot, &q, msg).await;
            } else {
                show_page(&bot, &q, &ctx, render_earn_badge(&ctx)).await;
            }
        }
        "earn.bio" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if args.first().copied() == Some("claim") {
                let msg = claim_promo_reward(&bot, &ctx, uid, "bio").await;
                alert(&bot, &q, msg).await;
            } else {
                show_page(&bot, &q, &ctx, render_earn_bio(&ctx)).await;
            }
        }
        "earn.follow" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if args.first().copied() == Some("claim") {
                let msg = claim_promo_reward(&bot, &ctx, uid, "follow").await;
                alert(&bot, &q, msg).await;
            } else {
                show_page(&bot, &q, &ctx, render_earn_follow(&ctx, uid).await).await;
            }
        }
        "help.home" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "help").await {
                Some(v) => v,
                None => render_help_home(&ctx).await,
            };
            show_page(&bot, &q, &ctx, page).await;
        }
        "help.search" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, render_help_search(&ctx).await).await;
        }
        "help.index" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, render_help_index(&ctx)).await;
        }
        "help.admin" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, render_help_admin()).await;
        }
        "help.growth" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, render_help_growth(&ctx)).await;
        }
        "help.commands" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, render_help_commands(&ctx)).await;
        }
        "help.announce" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, render_help_announce(&ctx)).await;
        }
        "help.support" => {
            alert(&bot, &q, format!("联系客服：请私聊 {} 或在本 Bot 内发送 /report 留言。", ctx.brand.backup_bot)).await;
        }
        "help.cmd_group" => {
            alert(&bot, &q, "请在群内发送 /config 打开群设置。").await;
        }
        "bot.clone" => {
            if ctx.owner_tg_uid.is_some() {
                alert(&bot, &q, "仅系统级 BOT 可以创建克隆机器人。").await;
                return Ok(());
            }
            let sub = args.first().copied().unwrap_or("");
            if sub == "cancel" {
                let _ = bot.answer_callback_query(q.id.clone()).await;
                ctx.inputs.remove(uid);
                if let Some(message) = q.regular_message() {
                    let _ = bot
                        .edit_message_text(message.chat.id, message.id, "已取消克隆机器人。")
                        .await;
                }
                return Ok(());
            }
            // 旧消息的 a:bot.clone:start 与新入口统一回到同一「克隆机器人」页，不再发送第二层嵌套提示。
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_clone_bot").await {
                Some(v) => v,
                None => crate::pages::render_me_clone_bot(&ctx),
            };
            show_page(&bot, &q, &ctx, page).await;
        }
        "ads.keyword" => {
            let sub = args.first().copied().unwrap_or("home");
            match sub {
                "home" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_page(&bot, &q, &ctx, render_keyword_ad_home(&ctx).await).await;
                }
                "hot" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_page(&bot, &q, &ctx, render_keyword_rank_hot(&ctx).await).await;
                }
                "expiring" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_page(&bot, &q, &ctx, render_keyword_rank_expiring(&ctx).await).await;
                }
                "view" => {
                    let token = args.get(1).copied().unwrap_or("");
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    match ctx.engine.storage.get_query_token(token).await.ok().flatten() {
                        Some(keyword) => {
                            show_page(&bot, &q, &ctx, render_keyword_rank_page(&ctx, uid, &keyword).await).await;
                        }
                        None => alert(&bot, &q, "关键词已失效，请重新输入 /key 关键词。").await,
                    }
                }
                "buy" => {
                    if let Some(message) = q.regular_message() {
                        if !message.chat.is_private() {
                            alert(&bot, &q, "请私聊机器人购买关键词排名广告。").await;
                            return Ok(());
                        }
                    }
                    let token = args.get(1).copied().unwrap_or("");
                    let Some(rank) = args.get(2).and_then(|s| s.parse::<i32>().ok()) else {
                        alert(&bot, &q, "名次参数无效。").await;
                        return Ok(());
                    };
                    let Some(keyword) = ctx.engine.storage.get_query_token(token).await.ok().flatten() else {
                        alert(&bot, &q, "关键词已失效，请重新输入 /key 关键词。").await;
                        return Ok(());
                    };
                    let Some(slot) = primary_keyword_rank_slot(ctx.engine.storage.as_ref()).await.ok().flatten() else {
                        alert(&bot, &q, "关键词排名广告暂未配置。").await;
                        return Ok(());
                    };
                    match quote_keyword_rank_order(
                        ctx.engine.storage.as_ref(),
                        &slot,
                        uid,
                        &keyword,
                        rank,
                        Utc::now(),
                    )
                    .await
                    {
                        Ok(order) => {
                            let _ = bot.answer_callback_query(q.id.clone()).await;
                            show_page(&bot, &q, &ctx, render_keyword_rank_quote(&ctx, uid, order.id).await).await;
                        }
                        Err(e) => alert(&bot, &q, format!("无法购买：{}", e)).await,
                    }
                }
                "quote" => {
                    let Some(order_id) = args.get(1).and_then(|s| s.parse::<i64>().ok()) else {
                        alert(&bot, &q, "订单参数无效。").await;
                        return Ok(());
                    };
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_page(&bot, &q, &ctx, render_keyword_rank_quote(&ctx, uid, order_id).await).await;
                }
                "remind" | "unremind" => {
                    let token = args.get(1).copied().unwrap_or("");
                    let Some(rank) = args.get(2).and_then(|s| s.parse::<i32>().ok()) else {
                        alert(&bot, &q, "名次参数无效。").await;
                        return Ok(());
                    };
                    let Some(keyword) = ctx.engine.storage.get_query_token(token).await.ok().flatten() else {
                        alert(&bot, &q, "关键词已失效，请重新输入 /key 关键词。").await;
                        return Ok(());
                    };
                    let subscribed = sub == "remind";
                    match set_keyword_rank_reminder(
                        ctx.engine.storage.as_ref(),
                        uid,
                        &keyword,
                        rank,
                        subscribed,
                    )
                    .await
                    {
                        Ok(()) => {
                            if subscribed {
                                let inventory_key = keyword_rank_inventory_key(&keyword, rank);
                                if let Ok(orders) = ctx
                                    .engine
                                    .storage
                                    .list_ad_orders_for_keyword(AD_KIND_KEYWORD_RANK, &keyword, 500)
                                    .await
                                {
                                    if let Some(order) = orders.iter().find(|o| {
                                        o.rank_position == Some(rank)
                                            && o.status == AD_ORDER_ACTIVE
                                            && o.ends_at.is_some()
                                    }) {
                                        if let Some(expires_at) = order.ends_at {
                                            crate::jobs::enqueue_keyword_rank_reminder(
                                                &ctx,
                                                uid,
                                                &keyword,
                                                rank,
                                                &inventory_key,
                                                order.id,
                                                expires_at,
                                            )
                                            .await;
                                        }
                                    }
                                }
                            }
                            let _ = bot.answer_callback_query(q.id.clone()).await;
                            show_page(
                                &bot,
                                &q,
                                &ctx,
                                render_keyword_rank_reminder(&ctx, uid, &keyword, rank, subscribed).await,
                            )
                            .await;
                        }
                        Err(e) => alert(&bot, &q, format!("操作失败：{}", e)).await,
                    }
                }
                "busy" => {
                    alert(&bot, &q, "该名次当前不可购买，请选择其他名次或订阅到期提醒。").await;
                }
                _ => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_page(&bot, &q, &ctx, render_keyword_ad_home(&ctx).await).await;
                }
            }
        }
        "ads.center" => {
            match args.first().copied() {
                Some("buy") => {
                    let Some(slot_id) = args.get(1).and_then(|s| s.parse::<i64>().ok()) else {
                        alert(&bot, &q, "广告位参数无效。").await;
                        return Ok(());
                    };
                    crate::handlers::ad_order_start(&bot, &q, &ctx, slot_id).await?;
                }
                Some("confirm") => {
                    let key = args.get(1).copied().unwrap_or("");
                    crate::handlers::ad_order_confirm(&bot, &q, &ctx, key).await?;
                }
                Some("cancel") => {
                    let key = args.get(1).copied();
                    crate::handlers::ad_order_cancel(&bot, &q, &ctx, key).await?;
                }
                Some("order") => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    let Some(order_id) = args.get(1).and_then(|s| s.parse::<i64>().ok()) else {
                        alert(&bot, &q, "订单参数无效。").await;
                        return Ok(());
                    };
                    match render_ad_order_page(&ctx, uid, order_id).await {
                        Some(page) => show_page(&bot, &q, &ctx, page).await,
                        None => alert(&bot, &q, "订单不存在或无权查看。").await,
                    }
                }
                Some("pay") => {
                    let Some(order_id) = args.get(1).and_then(|s| s.parse::<i64>().ok()) else {
                        alert(&bot, &q, "订单参数无效。").await;
                        return Ok(());
                    };
                    crate::handlers::ad_order_pay(&bot, &q, &ctx, order_id).await?;
                }
                Some("creative") => {
                    let Some(order_id) = args.get(1).and_then(|s| s.parse::<i64>().ok()) else {
                        alert(&bot, &q, "订单参数无效。").await;
                        return Ok(());
                    };
                    crate::handlers::ad_order_creative_start(&bot, &q, &ctx, order_id).await?;
                }
                Some("recharge") => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    if args.get(1).copied() == Some("okpay") {
                        let Some(order_id) = args.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                            alert(&bot, &q, "订单参数无效。").await;
                            return Ok(());
                        };
                        if let Some(mut page) = crate::capabilities::planned_page("me.recharge.okpay") {
                            page.rows.push(vec![crate::page_view::ButtonSpec::callback(
                                "↩️ 返回订单",
                                format!("a:ads.center:order:{order_id}"),
                            )]);
                            show_page(&bot, &q, &ctx, page).await;
                        }
                    } else {
                        let Some(order_id) = args.get(1).and_then(|s| s.parse::<i64>().ok()) else {
                            alert(&bot, &q, "订单参数无效。").await;
                            return Ok(());
                        };
                        let owned = ctx
                            .engine
                            .storage
                            .get_ad_order(order_id)
                            .await
                            .ok()
                            .flatten()
                            .filter(|o| o.owner_tg_uid == uid);
                        if owned.is_some() {
                            show_page(&bot, &q, &ctx, render_ad_order_recharge(order_id)).await;
                        } else {
                            alert(&bot, &q, "订单不存在或无权查看。").await;
                        }
                    }
                }
                Some(kind) if ad_kind_valid(kind) => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_page(&bot, &q, &ctx, crate::pages::render_ads_center(&ctx, uid, kind).await).await;
                }
                _ => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_page(&bot, &q, &ctx, crate::pages::render_ads_center(&ctx, uid, "").await).await;
                }
            }
        }
        "wallet.withdraw" => {
            let sub = args.first().copied().unwrap_or("");
            match sub {
                "new" => withdraw_prompt(&bot, &q, &ctx).await?,
                "cancel" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    let _ = ctx.inputs.take(uid);
                    if let Some(message) = q.regular_message() {
                        let _ = bot
                            .edit_message_text(message.chat.id, message.id, "已取消提现申请。")
                            .await;
                    }
                }
                _ => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_page(&bot, &q, &ctx, render_wallet_withdraw(&ctx, uid).await).await;
                }
            }
        }
        "search.peer" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let peer = args.first().and_then(|s| s.parse::<i64>().ok());
            let back_qid = args.get(1).copied().unwrap_or_default();
            if let Some(peer_id) = peer {
                if let Ok(card) = ctx.engine.build_peer_preview_for(peer_id, ctx.endpoint.profile_mode).await {
                    let actor = actor_from_callback(&q, &ctx);
                    let trace = trace_from_callback_data(q.data.as_deref());
                    let (html, kb) = page_parts_tracked(
                        &ctx,
                        &actor,
                        actor.entry_kind,
                        &trace,
                        render_peer_preview_card(&card, back_qid),
                    )
                    .await;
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
        _ => {
            if let Some(page) = crate::capabilities::planned_page(capability) {
                let _ = bot.answer_callback_query(q.id.clone()).await;
                show_page(&bot, &q, &ctx, page).await;
            } else {
                let _ = bot.answer_callback_query(q.id).await;
            }
        }
    }
    Ok(())
}

/// 提现输入态：把提现金额与地址的输入收口到 PendingInput（取代 maotan 的 /withdraw 命令）。
async fn withdraw_prompt(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    if let Some(message) = q.regular_message() {
        if message.chat.is_group() || message.chat.is_supergroup() {
            alert(bot, q, "请私聊机器人申请提现。").await;
            return Ok(());
        }
    }
    let _ = bot.answer_callback_query(q.id.clone()).await;
    let Some(message) = q.regular_message() else {
        return Ok(());
    };
    let min_usdt = ctx.withdraw_min_cents as f64 / 100.0;
    let prompt = format!(
        "💸 <b>申请提现</b>\n\n请发送：<code>金额 收款地址</code>\n例如：<code>10 T...</code>（USDT-TRC20）或 <code>10 UQ...</code>（TON）\n\n• 单笔最低 <code>${:.2}</code>\n• 提交后冻结对应收益，管理员审核通过后打款\n• 发送 /cancel 取消",
        min_usdt
    );
    let markup = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        "取消提现",
        "a:wallet.withdraw:cancel",
    )]]);
    if let Ok(sent) = bot
        .send_message(message.chat.id, prompt)
        .parse_mode(ParseMode::Html)
        .reply_markup(markup)
        .await
    {
        ctx.inputs.prune(INPUT_TTL);
        ctx.inputs.set(
            q.from.id.0 as i64,
            PendingInput::new(InputKind::WithdrawRequest, message.chat.id.0, sent.id.0),
        );
    }
    Ok(())
}

async fn recharge_custom_prompt(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    order_id: Option<i64>,
) -> std::result::Result<(), teloxide::RequestError> {
    if let Some(message) = q.regular_message() {
        if message.chat.is_group() || message.chat.is_supergroup() {
            alert(bot, q, "请私聊机器人进行充值。").await;
            return Ok(());
        }
    }
    let Some(payment) = &ctx.payment else {
        alert(bot, q, "当前实例未配置在线支付。").await;
        return Ok(());
    };
    let _ = bot.answer_callback_query(q.id.clone()).await;
    crate::handlers::set_recharge_return_order(ctx, q.from.id.0 as i64, order_id).await;
    if let Some(message) = q.regular_message() {
        let (min_usdt, max_usdt) = (
            payment.settings().min_cents as f64 / 100.0,
            payment.settings().max_cents as f64 / 100.0,
        );
        let prompt = format!(
            "✏️ <b>请输入要充值的金额（USDT）</b>\n\n直接发送数字即可，例如 <code>12.5</code> 或 <code>$20</code>。\n范围：<code>${:.2} – ${:.2}</code>。\n发送 /cancel 或点下方按钮取消。",
            min_usdt, max_usdt
        );
        let markup = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
            "取消充值",
            "a:me.recharge:cancel",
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
            ctx.inputs.prune(INPUT_TTL);
            ctx.inputs.set(
                q.from.id.0 as i64,
                PendingInput::new(InputKind::RechargeAmount, message.chat.id.0, id),
            );
        }
    }
    Ok(())
}

async fn recharge_preset(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    cents: i64,
    order_id: Option<i64>,
) -> std::result::Result<(), teloxide::RequestError> {
    if let Some(message) = q.regular_message() {
        if message.chat.is_group() || message.chat.is_supergroup() {
            alert(bot, q, "请私聊机器人进行充值。").await;
            return Ok(());
        }
    }
    let Some(payment) = &ctx.payment else {
        alert(bot, q, "当前实例未配置在线支付。").await;
        return Ok(());
    };
    let _ = bot.answer_callback_query(q.id.clone()).await;
    match payment.create_order(q.from.id.0 as i64, cents).await {
        Ok(order) => {
            let url = order.payment_url.clone().unwrap_or_default();
            let mut rows = Vec::new();
            if let Ok(parsed) = url.parse() {
                rows.push(vec![InlineKeyboardButton::url("💳 打开收银台", parsed)]);
            }
            if let Some(oid) = order_id {
                rows.push(vec![InlineKeyboardButton::callback(
                    "↩️ 返回广告订单",
                    format!("a:ads.center:order:{oid}"),
                )]);
            }
            if !rows.is_empty() {
                let kb = InlineKeyboardMarkup::new(rows);
                if let Some(message) = q.regular_message() {
                    let _ = bot
                        .edit_message_text(
                            message.chat.id,
                            message.id,
                            format!(
                                "🧾 充值订单 <code>{}</code>\n金额 <code>${:.2}</code>\n支付成功后自动到账；返回广告订单即可继续支付。",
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
            alert(bot, q, format!("创建订单失败：{e}")).await;
        }
    }
    Ok(())
}

async fn handle_group(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
    rest: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let mut it = rest.splitn(2, ':');
    let Some(cid) = it.next().and_then(|s| s.parse::<i64>().ok()) else {
        let _ = bot.answer_callback_query(q.id).await;
        return Ok(());
    };
    let action = it.next().unwrap_or_default();
    if !is_chat_admin(&bot, ChatId(cid), q.from.id.0 as i64).await {
        alert(&bot, &q, "只有群主或管理员可以修改设置。").await;
        return Ok(());
    }
    let _ = bot.answer_callback_query(q.id.clone()).await;
    let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(cid).await else {
        return Ok(());
    };
    match action {
        "view" => {}
        "search" => gs.search_enabled = !gs.search_enabled,
        "trigger" => {
            gs.trigger_mode = if gs.trigger_mode == "prefix" {
                "all".to_string()
            } else {
                "prefix".to_string()
            }
        }
        "index" => gs.allow_public_index = !gs.allow_public_index,
        "safe" => gs.safe_mode = !gs.safe_mode,
        "captcha" => gs.captcha_enabled = !gs.captcha_enabled,
        "welcome" => {
            if gs.welcome_config.is_some() {
                gs.welcome_config = None;
            } else {
                gs.welcome_config = Some(serde_json::json!({
                    "text": "欢迎加入本群！请先阅读群规，友好交流。",
                    "delete_after_secs": 60
                }));
            }
        }
        _ => {}
    }
    let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
    let actor = actor_from_callback(&q, &ctx);
    let trace = trace_from_callback_data(q.data.as_deref());
    let (text, kb) = page_parts_tracked(
        &ctx,
        &actor,
        actor.entry_kind,
        &trace,
        render_group_config_page(&ctx, &gs),
    )
    .await;
    if let Some(message) = q.regular_message() {
        let _ = bot
            .edit_message_text(message.chat.id, message.id, text)
            .parse_mode(ParseMode::Html)
            .reply_markup(kb)
            .await;
    }
    Ok(())
}

async fn handle_search(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
    data: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    // s:<search_task_id>:<cat>:<vsub>:<sort>:<page>:<kind>:<minor>
    // 兼容旧 s|qid|... 已发出的消息（qid 可以是旧 query_token 或新 task id）。
    let parsed = crate::render::parse_search_callback(data);
    let legacy: Vec<&str> = data.split('|').skip(1).collect();
    let get = |i: usize, d: &'static str| legacy.get(i).copied().unwrap_or(d);
    let qid = parsed.as_ref().map(|p| p.qid).unwrap_or_else(|| get(0, ""));
    let cat_str = parsed.as_ref().map(|p| p.cat).unwrap_or_else(|| get(1, "all"));
    let vsub_str = parsed.as_ref().map(|p| p.vsub).unwrap_or_else(|| get(2, "all"));
    let sort_str = parsed.as_ref().map(|p| p.sort).unwrap_or_else(|| get(3, "rel"));
    let cursor_str = parsed
        .as_ref()
        .and_then(|p| p.cursor)
        .unwrap_or_else(|| get(4, ""));
    let kind_str = parsed.as_ref().map(|p| p.kind).unwrap_or_else(|| get(5, "all"));
    let minor_filter = parsed.as_ref().map(|p| p.minor).unwrap_or_else(|| get(6, "0") == "1");
    let caller = q.from.id.0 as i64;
    let in_group = q
        .regular_message()
        .map(|m| m.chat.is_group() || m.chat.is_supergroup())
        .unwrap_or(false);
    let group_chat_id = q.regular_message().map(|m| m.chat.id.0);
    let actor = actor_from_callback(&q, &ctx);

    let search_task = if let Ok(task_id) = qid.parse::<i64>() {
        ctx.engine.storage.get_search_task(task_id).await.ok().flatten()
    } else {
        ctx.engine.storage.get_search_task_by_token(qid).await.ok().flatten()
    };
    if let Some(task) = &search_task {
        let in_own_group = in_group
            && task.source_group_id.is_some()
            && task.source_group_id == group_chat_id;
        if !in_own_group && task.tg_user_id.is_some_and(|uid| uid != caller) {
            alert(&bot, &q, "这不是你的搜索结果，请重新发送关键词。").await;
            return Ok(());
        }
        if task.expires_at.is_some_and(|at| at <= Utc::now()) {
            alert(&bot, &q, "这条搜索已过期，请重新发送关键词。").await;
            return Ok(());
        }
    }
    let raw_query = match &search_task {
        Some(task) if !task.keyword.trim().is_empty() => task.keyword.clone(),
        _ => match ctx.engine.storage.get_query_token(qid).await.ok().flatten() {
            Some(query) => query,
            None => {
                alert(&bot, &q, "这条搜索已过期，请重新发送关键词。").await;
                return Ok(());
            }
        },
    };
    let trace = TrafficRef {
        traffic_token: search_task.as_ref().and_then(|t| t.traffic_token.clone()),
        search_task_id: search_task.as_ref().map(|t| t.id),
        ..Default::default()
    };
    if let Some(task) = &search_task {
        let payload = serde_json::json!({
            "cat": cat_str,
            "vsub": vsub_str,
            "sort": sort_str,
            "cursor": cursor_str,
            "kind": kind_str,
            "minor_filter": minor_filter,
        });
        let event = TrafficEvent::new(TRAFFIC_EVENT_CLICK, &actor, &trace)
            .with_attribution(AttributionLevel::Direct)
            .with_surface("search_callback")
            .with_target("search_page", task.keyword.clone(), "")
            .with_meta(payload);
        let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
    }
    let (branch_filter, kind_from_legacy) = match cat_str {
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
    let entry_kind = search_task
        .as_ref()
        .map(|t| {
            if t.entry_kind.trim().is_empty() {
                actor.entry_kind.as_str().to_string()
            } else {
                t.entry_kind.clone()
            }
        })
        .unwrap_or_else(|| actor.entry_kind.as_str().to_string());
    let req = SearchRequest {
        raw_query,
        category_filter: DocKind::from_str_lossy(cat_str),
        branch_filter,
        video_filter: {
            let parsed = VideoSubFilter::from_code(vsub_str);
            let declared = sousou_algo::vertical::current()
                .quick_filters()
                .iter()
                .any(|(c, _)| *c == vsub_str);
            if vsub_str == "all" || parsed.code() == vsub_str || declared {
                parsed
            } else {
                VideoSubFilter::All
            }
        },
        facets,
        minor_filter,
        sort_mode: SortMode::from_code(sort_str),
        cursor: if cursor_str.is_empty() { None } else { Some(cursor_str.to_string()) },
        page_size: 8,
        tg_user_id: Some(caller),
        source_group_id: search_task
            .as_ref()
            .and_then(|t| t.source_group_id)
            .or_else(|| if in_group { group_chat_id } else { None }),
        bot_profile: ctx.endpoint.profile_mode,
        bot_username: ctx.endpoint.username.clone(),
        explain: false,
        record_search_log: false,
        search_task_id: search_task.as_ref().map(|t| t.id),
        entry_kind,
        traffic_token: search_task.as_ref().and_then(|t| t.traffic_token.clone()),
        identity_source: IdentitySource::TelegramCallback.as_str().to_string(),
    };
    match ctx.engine.search(req.clone()).await {
        Ok(resp) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let builder = crate::render_frame::live_link_builder(&ctx);
            let tracked = build_search_tracked_links(&resp, &req, &actor, &trace, &builder).await;
            let page = render_search_page(
                &resp,
                &req,
                qid,
                ctx.endpoint.companion_bot_username.as_deref(),
                Some(&tracked),
                if in_group { PageContext::Group } else { PageContext::Private },
            );
            let (html, kb) = page_parts_tracked(&ctx, &actor, actor.entry_kind, &trace, page).await;
            if let Some(message) = q.regular_message() {
                let _ = bot
                    .edit_message_text(message.chat.id, message.id, html)
                    .parse_mode(ParseMode::Html)
                    .disable_link_preview(true)
                    .reply_markup(kb)
                    .await;
            }
        }
        Err(SousouError::InvalidCursor(_)) => {
            alert(&bot, &q, "搜索结果已过期，请重新发送关键词。").await;
        }
        Err(_) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
        }
    }
    Ok(())
}
