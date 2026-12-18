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
    render_earn_badge, render_earn_bio, render_earn_home, render_help_admin,
    render_help_announce, render_help_commands, render_help_growth, render_help_home,
    render_group_config_page, render_help_index, render_help_search, render_hot_page, render_me_assets, render_me_bills,
    render_me_growth, render_me_invite, render_me_marketing, render_me_overview, render_me_recharge,
    render_me_recall, render_me_report, render_me_usdt, render_rank_board, render_rank_overview,
    render_wallet_withdraw, set_growth_flag, show_callback_page, tg_display_name,
    weekly_report_enabled, growth_flag,
};
use crate::render::{render_peer_preview_card, render_search_page, PageContext};
use chrono::Utc;
use sousou_core::*;
use teloxide::prelude::*;
use teloxide::sugar::request::RequestLinkPreviewExt;
use teloxide::types::{
    CallbackQuery, ChatId, ChatPermissions, InlineKeyboardButton, InlineKeyboardMarkup, MessageId,
    ParseMode, UserId,
};
use tracing::warn;

fn page_parts(page: PageView) -> (String, InlineKeyboardMarkup) {
    match page.into_telegram() {
        Ok(parts) => parts,
        Err(err) => {
            warn!("page view rejected: {err}");
            (
                "页面暂时无法显示，请返回 /start 重试。".to_string(),
                InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()),
            )
        }
    }
}


async fn show_page(bot: &TgBot, q: &CallbackQuery, page: PageView) {
    let (text, kb) = page_parts(page);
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
    // 入群验证按钮（旧格式 `cap|chat|user` / 预留 `cap:chat:user`）。
    if let Some(rest) = data.strip_prefix("cap|").or_else(|| data.strip_prefix("cap:")) {
        let mut it = rest.split(['|', ':']);
        let chat = it.next().and_then(|s| s.parse::<i64>().ok());
        let user = it.next().and_then(|s| s.parse::<i64>().ok());
        if user == Some(q.from.id.0 as i64) {
            if let (Some(cid), Some(uid)) = (chat, user) {
                let _ = bot
                    .restrict_chat_member(ChatId(cid), UserId(uid as u64), ChatPermissions::all())
                    .await;
            }
            let _ = bot
                .answer_callback_query(q.id)
                .text("✅ 验证成功，欢迎加入！")
                .show_alert(true)
                .await;
        } else {
            alert(&bot, &q, "这不是你的验证按钮。").await;
        }
        return Ok(());
    }
    let _ = bot.answer_callback_query(q.id).await;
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
        show_page(&bot, &q, start_page(&ctx).await).await;
        return Ok(());
    }
    let uid = q.from.id.0 as i64;
    let name = tg_display_name(&q.from);
    let open_new = node_id != 0 && menu_node_opens_new_message(&ctx, node_id).await;
    match render_menu_node(&ctx, uid, &name, node_id).await {
        Some(page) => {
            let (text, kb) = page_parts(page);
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
            show_page(&bot, &q, start_page(&ctx).await).await;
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
            show_page(&bot, &q, render_hot_page(&ctx, window).await).await;
        }
        "discover.categories" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let idx = args.first().and_then(|s| s.parse::<usize>().ok());
            let page = match idx {
                Some(_) => render_discover_keywords(&ctx, idx).await,
                None => render_discover_categories(&ctx).await,
            };
            show_page(&bot, &q, page).await;
        }
        "ranking.overview" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, render_rank_overview(&ctx).await).await;
        }
        "ranking.board" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let key = args.first().copied().unwrap_or("");
            show_page(&bot, &q, render_rank_board(&ctx, key).await).await;
        }
        "me.overview" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_overview").await {
                Some(v) => v,
                None => render_me_overview(&ctx, uid, &name).await,
            };
            show_page(&bot, &q, page).await;
        }
        "me.marketing" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_marketing").await {
                Some(v) => v,
                None => render_me_marketing(&ctx, uid).await,
            };
            show_page(&bot, &q, page).await;
        }
        "me.billing" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, render_me_bills(&ctx, uid).await).await;
        }
        "me.recharge" => {
            let sub = args.first().copied().unwrap_or("root");
            match sub {
                "usdt" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    show_page(&bot, &q, render_me_usdt(&ctx)).await;
                }
                "okpay" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    if let Some(page) = crate::capabilities::planned_page("me.recharge.okpay") {
                        show_page(&bot, &q, page).await;
                    }
                }
                "custom" => {
                    recharge_custom_prompt(&bot, &q, &ctx).await?;
                }
                "cancel" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    if let Some(input) = ctx.inputs.take(uid) {
                        if let Some(message) = q.regular_message() {
                            let _ = bot
                                .edit_message_text(message.chat.id, MessageId(input.prompt_id), "已取消充值。")
                                .await;
                        }
                    }
                }
                digits if digits.parse::<i64>().is_ok() => {
                    recharge_preset(&bot, &q, &ctx, digits.parse::<i64>().unwrap_or(0)).await?;
                }
                "marketing" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    let page = match try_render_tree_page(&ctx, uid, &name, "me_recharge").await {
                        Some(v) => v,
                        None => render_me_recharge("a:me.marketing"),
                    };
                    show_page(&bot, &q, page).await;
                }
                _ => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    let page = match try_render_tree_page(&ctx, uid, &name, "me_recharge").await {
                        Some(v) => v,
                        None => render_me_recharge("a:me.overview"),
                    };
                    show_page(&bot, &q, page).await;
                }
            }
        }
        "me.invite" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_invite").await {
                Some(v) => v,
                None => render_me_invite(&ctx, uid, "a:me.overview").await,
            };
            show_page(&bot, &q, page).await;
        }
        "me.growth" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_growth").await {
                Some(v) => v,
                None => render_me_growth(&ctx, uid).await,
            };
            show_page(&bot, &q, page).await;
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
            show_page(&bot, &q, render_me_report(&ctx, uid).await).await;
        }
        "me.recall" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, render_me_recall(&ctx, uid).await).await;
        }
        "me.assets" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let kind = args.first().copied().unwrap_or("group");
            show_page(&bot, &q, render_me_assets(&ctx, uid, kind).await).await;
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
                show_page(&bot, &q, render_me_growth(&ctx, uid).await).await;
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
            show_page(&bot, &q, page).await;
        }
        "earn.invite" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "me_invite").await {
                Some(v) => v,
                None => render_me_invite(&ctx, uid, "a:earn.home").await,
            };
            show_page(&bot, &q, page).await;
        }
        "earn.badge" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if args.first().copied() == Some("claim") {
                let msg = claim_promo_reward(&bot, &ctx, uid, "badge").await;
                alert(&bot, &q, msg).await;
            } else {
                show_page(&bot, &q, render_earn_badge(&ctx)).await;
            }
        }
        "earn.bio" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if args.first().copied() == Some("claim") {
                let msg = claim_promo_reward(&bot, &ctx, uid, "bio").await;
                alert(&bot, &q, msg).await;
            } else {
                show_page(&bot, &q, render_earn_bio(&ctx)).await;
            }
        }
        "help.home" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let page = match try_render_tree_page(&ctx, uid, &name, "help").await {
                Some(v) => v,
                None => render_help_home(&ctx).await,
            };
            show_page(&bot, &q, page).await;
        }
        "help.search" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, render_help_search(&ctx).await).await;
        }
        "help.index" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, render_help_index(&ctx)).await;
        }
        "help.admin" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, render_help_admin()).await;
        }
        "help.growth" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, render_help_growth(&ctx)).await;
        }
        "help.commands" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, render_help_commands(&ctx)).await;
        }
        "help.announce" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, render_help_announce(&ctx)).await;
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
            match sub {
                "start" => clone_bot_prompt(&bot, &q, &ctx).await?,
                "cancel" => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    ctx.inputs.remove(uid);
                    if let Some(message) = q.regular_message() {
                        let _ = bot
                            .edit_message_text(message.chat.id, message.id, "已取消克隆机器人。")
                            .await;
                    }
                }
                _ => {
                    let _ = bot.answer_callback_query(q.id.clone()).await;
                    let page = match try_render_tree_page(&ctx, uid, &name, "me_clone_bot").await {
                        Some(v) => v,
                        None => crate::pages::render_me_clone_bot(&ctx),
                    };
                    show_page(&bot, &q, page).await;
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
                    show_page(&bot, &q, render_wallet_withdraw(&ctx, uid).await).await;
                }
            }
        }
        "search.peer" => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let peer = args.first().and_then(|s| s.parse::<i64>().ok());
            let back_qid = args.get(1).copied().unwrap_or_default();
            if let Some(peer_id) = peer {
                if let Ok(card) = ctx.engine.build_peer_preview(peer_id).await {
                    let (html, kb) = page_parts(render_peer_preview_card(&card, back_qid));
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
                show_page(&bot, &q, page).await;
            } else {
                let _ = bot.answer_callback_query(q.id).await;
            }
        }
    }
    Ok(())
}

/// 克隆机器人输入态：仅私聊可用，等待用户发送 @BotFather Token。
async fn clone_bot_prompt(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let Some(message) = q.regular_message() else {
        alert(bot, q, "请私聊系统级 BOT 创建克隆机器人。").await;
        return Ok(());
    };
    if !message.chat.is_private() {
        alert(bot, q, "请私聊系统级 BOT 创建克隆机器人。").await;
        return Ok(());
    }
    let uid = q.from.id.0 as i64;
    let owned = ctx
        .engine
        .storage
        .list_bot_instances()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|i| i.owner_tg_uid == Some(uid))
        .count();
    if owned >= crate::profile::MAX_SUB_BOTS_PER_USER {
        alert(
            bot,
            q,
            format!(
                "每个用户最多创建 {} 个克隆机器人，你已达到上限。",
                crate::profile::MAX_SUB_BOTS_PER_USER
            ),
        )
        .await;
        return Ok(());
    }
    let _ = bot.answer_callback_query(q.id.clone()).await;
    let prompt = crate::sub_bot::clone_prompt_text(&ctx.brand);
    let markup = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        "取消克隆",
        "a:bot.clone:cancel",
    )]]);
    if let Ok(sent) = bot
        .send_message(message.chat.id, prompt)
        .parse_mode(ParseMode::Html)
        .disable_link_preview(true)
        .reply_markup(markup)
        .await
    {
        ctx.inputs.prune(INPUT_TTL);
        ctx.inputs.set(
            uid,
            PendingInput::new(InputKind::CloneBotToken, message.chat.id.0, sent.id.0),
        );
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
            if let Ok(parsed) = url.parse() {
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
    let (text, kb) = page_parts(render_group_config_page(&ctx, &gs));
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
    // s:<qid>:<cat>:<vsub>:<sort>:<page>:<kind>:<minor>
    // 兼容旧 s|qid|cat|vsub|sort|page|kind|minor
    let p: Vec<&str> = if let Some(rest) = data.strip_prefix("s:") {
        std::iter::once(rest.split(':').next().unwrap_or("")).chain(rest.split(':').skip(1)).collect()
    } else {
        data.split('|').skip(1).collect()
    };
    let get = |i: usize, d: &'static str| p.get(i).copied().unwrap_or(d);
    let qid = get(0, "");
    let cat_str = get(1, "all");
    let vsub_str = get(2, "all");
    let sort_str = get(3, "rel");
    let page_str = get(4, "1");
    let kind_str = get(5, "all");
    let minor_str = get(6, "0");
    let minor_filter = minor_str == "1";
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
            alert(&bot, &q, "这不是你的搜索结果，请重新发送关键词。").await;
            return Ok(());
        }
        if task.expires_at.is_some_and(|at| at <= Utc::now()) {
            alert(&bot, &q, "这条搜索已过期，请重新发送关键词。").await;
            return Ok(());
        }
    }
    let Some(raw_query) = ctx.engine.storage.get_query_token(qid).await.ok().flatten() else {
        alert(&bot, &q, "这条搜索已过期，请重新发送关键词。").await;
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
        page: page_str.parse().unwrap_or(1),
        page_size: 8,
        tg_user_id: Some(q.from.id.0 as i64),
        source_group_id: None,
        bot_profile: ctx.endpoint.profile_mode,
        explain: false,
        record_search_log: false,
    };
    if let Ok(resp) = ctx.engine.search(req.clone()).await {
        let in_group = q.regular_message().map(|m| m.chat.is_group() || m.chat.is_supergroup()).unwrap_or(false);
        let (html, kb) = page_parts(render_search_page(
            &resp,
            &req,
            qid,
            ctx.endpoint.companion_bot_username.as_deref(),
            if in_group { PageContext::Group } else { PageContext::Private },
        ));
        if let Some(message) = q.regular_message() {
            let _ = bot
                .edit_message_text(message.chat.id, message.id, html)
                .parse_mode(ParseMode::Html)
                .disable_link_preview(true)
                .reply_markup(kb)
                .await;
        }
    }
    Ok(())
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versioned_menu_callback() {
        assert_eq!(parse_menu("abc123:42"), Some(("abc123", 42)));
        assert_eq!(parse_menu("abc123"), None);
        assert_eq!(parse_menu(":42"), None);
        assert_eq!(parse_menu("abc123:x"), None);
    }

    #[test]
    fn parses_capability_action() {
        let (cap, args) = parse_action("hot.window:3d");
        assert_eq!(cap, "hot.window");
        assert_eq!(args, vec!["3d"]);
        let (cap, args) = parse_action("me.recharge:usdt");
        assert_eq!(cap, "me.recharge");
        assert_eq!(args, vec!["usdt"]);
        assert_eq!(parse_action("nav.start").0, "nav.start");
    }

    #[test]
    fn page_view_adapter_keeps_utf8_callback_budget() {
        let page = PageView::new("t", "body")
            .row(vec![crate::page_view::ButtonSpec::callback("x", "a:nav.start")]);
        let (_, kb) = page.into_telegram().unwrap();
        assert_eq!(kb.inline_keyboard.len(), 1);
    }
}










