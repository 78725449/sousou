//! 菜单树渲染：`menu_items` 是 Bot 静态导航的唯一来源。
//! 渲染器只读取菜单树并映射成 Telegram 键盘，不在此处硬编码任何业务命令。

use crate::handlers::{html_escape, BotRuntimeContext};
use url::Url;
use crate::pages::{
    render_builtin_page, render_discover_categories, render_earn_home, render_hot_page,
    render_help_home, render_me_assets, render_me_overview, render_rank_board, render_rank_overview,
};

use sousou_core::*;
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup, WebAppInfo};
pub(crate) fn menu_node_label(it: &MenuItem) -> String {
    if it.icon.trim().is_empty() {
        it.label.clone()
    } else {
        format!("{} {}", it.icon, it.label)
    }
}

/// 某一父节点下的直接子节点（仅启用且可见）；slot / sort / id 稳定排序。
pub(crate) fn menu_items_for_parent(all: &[MenuItem], parent_id: Option<i64>) -> Vec<MenuItem> {
    let mut rows: Vec<MenuItem> = all
        .iter()
        .filter(|m| m.enabled && m.parent_id == parent_id && (m.visibility == "all" || m.visibility == "private"))
        .cloned()
        .collect();
    rows.sort_by(|a, b| a.slot.cmp(&b.slot).then(a.sort.cmp(&b.sort)).then(a.id.cmp(&b.id)));
    rows
}

/// 点击后是「内联变化」还是「下条打开」（新消息）。
pub(crate) fn menu_node_new_message(it: &MenuItem) -> bool {
    it.payload.get("mode").and_then(|v| v.as_str()) == Some("new_message")
}

pub(crate) async fn menu_node_opens_new_message(ctx: &BotRuntimeContext, node_id: i64) -> bool {
    ctx.engine
        .storage
        .list_menu_items()
        .await
        .ok()
        .and_then(|items| items.into_iter().find(|m| m.id == node_id))
        .map(|m| menu_node_new_message(&m))
        .unwrap_or(false)
}

/// 把菜单树节点映射成 Telegram 内联按钮。
pub(crate) fn menu_item_button(ctx: &BotRuntimeContext, it: &MenuItem) -> Option<InlineKeyboardButton> {
    let label = menu_node_label(it);
    let new_message = menu_node_new_message(it);
    match it.kind.as_str() {
        "url" => {
            let raw = it.payload.get("url").and_then(|v| v.as_str()).unwrap_or("");
            Url::parse(raw).ok().map(|u| InlineKeyboardButton::url(label, u))
        }
        "webapp" => {
            let raw = it.payload.get("url").and_then(|v| v.as_str()).unwrap_or("");
            Url::parse(raw)
                .ok()
                .map(|u| InlineKeyboardButton::web_app(label, WebAppInfo { url: u }))
        }
        "action" => match it.payload.get("action").and_then(|v| v.as_str()).unwrap_or("") {
            "add_to_group" => Url::parse(&format!("https://t.me/{}?startgroup=add", ctx.endpoint.username))
                .ok()
                .map(|u| InlineKeyboardButton::url(label, u)),
            "add_to_channel" => Url::parse(&format!("https://t.me/{}?startchannel=add", ctx.endpoint.username))
                .ok()
                .map(|u| InlineKeyboardButton::url(label, u)),
            "me" if !new_message => Some(InlineKeyboardButton::callback(label, "menu|me")),
            "earn" if !new_message => Some(InlineKeyboardButton::callback(label, "menu|earn")),
            "group_manage" if !new_message => Some(InlineKeyboardButton::callback(label, "me|assets|group")),
            "channel_manage" if !new_message => Some(InlineKeyboardButton::callback(label, "me|assets|channel")),
            _ => Some(InlineKeyboardButton::callback(label, format!("menu|node|{}", it.id))),
        },
        "hot_keywords" if !new_message => Some(InlineKeyboardButton::callback(label, "menu|hot")),
        "category_list" if !new_message => Some(InlineKeyboardButton::callback(label, "menu|discover")),
        "ranking_index" if !new_message => Some(InlineKeyboardButton::callback(label, "menu|rank")),
        "ranking_board" if !new_message => {
            let board = it.payload.get("board").and_then(|v| v.as_str()).unwrap_or("");
            if matches!(board, "newcomer" | "channel" | "group" | "video") {
                Some(InlineKeyboardButton::callback(label, format!("rank|{board}")))
            } else {
                Some(InlineKeyboardButton::callback(label, "menu|rank"))
            }
        }
        "page" if !new_message => Some(InlineKeyboardButton::callback(label, "menu|help")),
        _ => Some(InlineKeyboardButton::callback(label, format!("menu|node|{}", it.id))),
    }
}

pub(crate) fn menu_rows_for(ctx: &BotRuntimeContext, items: &[MenuItem]) -> Vec<Vec<InlineKeyboardButton>> {
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut current_slot = i32::MIN;
    for it in items {
        let Some(btn) = menu_item_button(ctx, it) else { continue };
        if it.slot != current_slot {
            rows.push(Vec::new());
            current_slot = it.slot;
        }
        if let Some(row) = rows.last_mut() {
            row.push(btn);
        }
    }
    rows
}

/// 根菜单（/start 编排层）行：来自 menu_items 中 parent_id IS NULL 的根节点。
pub(crate) async fn configured_menu_rows(ctx: &BotRuntimeContext) -> Vec<Vec<InlineKeyboardButton>> {
    let all = ctx.engine.storage.list_menu_items().await.unwrap_or_default();
    let roots = menu_items_for_parent(&all, None);
    if roots.is_empty() {
        return Vec::new();
    }
    menu_rows_for(ctx, &roots)
}

pub(crate) async fn root_welcome_text(ctx: &BotRuntimeContext) -> String {
    ctx.engine
        .storage
        .get_setting("bot_menu_root_text")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| START_WELCOME.to_string())
}

const START_WELCOME: &str = concat!(
    "🐱 <b>欢迎使用【搜搜 SouSou】全网搜片 &amp; 热推引擎</b>\n\n",
    "直接发送任意<b>关键词 / 番号(如 SSNI-888) / 频道名 / 技术术语</b>即可毫秒级搜索：\n",
    "• 🎬 <b>视频专享增强</b>：自动置顶直出完整正片，重锤30秒VIP引流假片，支持 <code>长片&gt;15m / 高清 / 中字</code> 筛选\n",
    "• 🐾 <b>X 风格刷热推</b>：点击下方按钮或左下角菜单 <b>[🐾 刷热推]</b> 即可像刷 X 一样沉浸式刷遍 TG 长片与热榜\n",
    "• 🔎 在任意聊天输入 <code>@机器人用户名 关键词</code> 也能直接搜\n",
    "• 📥 <code>/submit @频道或链接</code>：先把机器人设为管理员，再提交群组/频道收录\n",
    "• 🔥 <code>/hotkeys</code> 热搜 · <code>/rank</code> 群频道榜 · <code>/invite</code> 邀请好友\n",
    "• 💰 钱包、提现、广告与增长：打开「我的」菜单；群管理发 <code>/config</code>\n",
    "• 📢 官方防失联导航频道：@sousou_cn | 专享备用号：@sousou_vip_bot"
);

/// /start 固定入口行（WebApp / 拉进群 / 内联搜索），不来自 menu_items。
pub(crate) fn start_fixed_rows(ctx: &BotRuntimeContext) -> Vec<Vec<InlineKeyboardButton>> {
    let mut rows = Vec::new();
    if let Some(base) = &ctx.public_base_url {
        if base.starts_with("https://") {
            if let Ok(feed_url) = Url::parse(&format!("{}/feed", base.trim_end_matches('/'))) {
                rows.push(vec![InlineKeyboardButton::web_app(
                    "🐾 全屏打开 X 风格刷片热推流",
                    WebAppInfo { url: feed_url },
                )]);
            }
        }
    }
    // startgroup deep link: Telegram asks the user to pick a group and adds the bot.
    if let Ok(add_url) = Url::parse(&format!("https://t.me/{}?startgroup=add", ctx.endpoint.username)) {
        rows.push(vec![InlineKeyboardButton::url("➕ 拉我进群（群主赚搜索分成）", add_url)]);
    }
    rows.push(vec![InlineKeyboardButton::switch_inline_query_current_chat("🔎 试试内联搜索", "")]);
    rows
}

/// /start 主菜单键盘（固定入口 + 编排层 menu_items）。
pub(crate) async fn start_menu_rows(ctx: &BotRuntimeContext) -> Vec<Vec<InlineKeyboardButton>> {
    let mut rows = start_fixed_rows(ctx);
    rows.extend(configured_menu_rows(ctx).await);
    rows
}

pub(crate) fn menu_back_callback(node: &MenuItem) -> String {
    match node.parent_id {
        Some(pid) => format!("menu|node|{pid}"),
        None => "menu|home".to_string(),
    }
}

/// 渲染任意菜单树节点：builtin 动态页 / submenu 自定义子菜单 / 叶子快捷方式。
pub(crate) fn menu_node_text_override(node: &MenuItem, default_text: String) -> String {
    if node.body_text.trim().is_empty() { default_text } else { node.body_text.clone() }
}

pub(crate) async fn render_menu_node(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    node_id: i64,
) -> Option<(String, InlineKeyboardMarkup)> {
    let all = ctx.engine.storage.list_menu_items().await.ok()?;
    let node = all
        .iter()
        .find(|m| m.id == node_id && m.enabled && (m.visibility == "all" || m.visibility == "private"))?;
    let children = menu_items_for_parent(&all, Some(node.id));
    let back_cb = menu_back_callback(node);
    match node.kind.as_str() {
        "builtin" => {
            let page = node.payload.get("page").and_then(|v| v.as_str()).unwrap_or("");
            let (default_text, dynamic_kb) = render_builtin_page(ctx, uid, display_name, page, &back_cb).await?;
            let text = menu_node_text_override(node, default_text);
            let mut rows = dynamic_kb.inline_keyboard;
            rows.extend(menu_rows_for(ctx, &children));
            rows.push(vec![InlineKeyboardButton::callback("🔙 返回", back_cb)]);
            Some((text, InlineKeyboardMarkup::new(rows)))
        }
        "submenu" => {
            let text = if node.body_text.trim().is_empty() {
                format!("<b>{}</b>", html_escape(&node.label))
            } else {
                node.body_text.clone()
            };
            let mut rows = menu_rows_for(ctx, &children);
            rows.push(vec![InlineKeyboardButton::callback("🔙 返回", back_cb)]);
            Some((text, InlineKeyboardMarkup::new(rows)))
        }
        "hot_keywords" => {
            let (text, kb) = render_hot_page(ctx, HotWindow::DEFAULT).await;
            Some((menu_node_text_override(node, text), kb))
        }
        "category_list" => {
            let (text, kb) = render_discover_categories(ctx).await;
            Some((menu_node_text_override(node, text), kb))
        }
        "ranking_index" => {
            let (text, kb) = render_rank_overview(ctx).await;
            Some((menu_node_text_override(node, text), kb))
        }
        "ranking_board" => {
            let board = node.payload.get("board").and_then(|v| v.as_str()).unwrap_or("");
            let (text, kb) = render_rank_board(ctx, board).await;
            Some((menu_node_text_override(node, text), kb))
        }
        "page" => {
            let (text, kb) = render_help_home(ctx).await;
            Some((menu_node_text_override(node, text), kb))
        }
        "action" => {
            let page = match node.payload.get("action").and_then(|v| v.as_str()).unwrap_or("") {
                "me" => Some(render_me_overview(ctx, uid, display_name).await),
                "earn" => Some(render_earn_home(ctx, uid).await),
                "group_manage" => Some(render_me_assets(ctx, uid, "group").await),
                "channel_manage" => Some(render_me_assets(ctx, uid, "channel").await),
                _ => None,
            };
            page.map(|(text, kb)| (menu_node_text_override(node, text), kb))
        }
        _ => {
            if children.is_empty() {
                None
            } else {
                let text = if node.body_text.trim().is_empty() {
                    format!("<b>{}</b>", html_escape(&node.label))
                } else {
                    node.body_text.clone()
                };
                let mut rows = menu_rows_for(ctx, &children);
                rows.push(vec![InlineKeyboardButton::callback("🔙 返回", back_cb)]);
                Some((text, InlineKeyboardMarkup::new(rows)))
            }
        }
    }
}

/// 兼容旧的 menu|me / me|overview 等回调：如果树里已有对应内置页节点，优先走可编排的树节点。
pub(crate) async fn try_render_tree_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    page: &str,
) -> Option<(String, InlineKeyboardMarkup)> {
    let all = ctx.engine.storage.list_menu_items().await.ok()?;
    let node = all
        .iter()
        .filter(|m| {
            m.enabled && m.kind == "builtin" && m.payload.get("page").and_then(|v| v.as_str()) == Some(page)
        })
        .min_by_key(|m| (m.parent_id.is_some() as u8, m.slot, m.sort, m.id))?;
    render_menu_node(ctx, uid, display_name, node.id).await
}



