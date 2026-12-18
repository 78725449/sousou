//! 菜单树渲染：`menu_items` 是 Bot 静态导航的唯一来源。
//! 渲染器只读取菜单树并映射成 Telegram 键盘，不在此处硬编码任何业务命令。
//! 对外回调统一为 `m:<menu_hash>:<node_id>`；菜单树一变，旧按钮自然失效。

use crate::handlers::{html_escape, BotRuntimeContext};
use crate::page_view::PageView;
use crate::pages::{
    render_builtin_page, render_discover_categories, render_earn_home, render_hot_page,
    render_help_home, render_me_assets, render_me_overview, render_rank_board, render_rank_overview,
};
use sha2::{Digest, Sha256};
use sousou_core::*;
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup, WebAppInfo};
use url::Url;

/// 菜单树版本：只由可渲染字段决定，后台任何可见变更都会换 hash。
pub(crate) fn menu_hash(items: &[MenuItem]) -> String {
    let mut buf = String::new();
    for m in items {
        buf.push_str(&format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{};",
            m.id,
            m.parent_id.unwrap_or(0),
            m.slot,
            m.sort,
            m.label,
            m.icon,
            m.kind,
            m.payload,
            m.visibility,
            m.enabled
        ));
    }
    let mut hasher = Sha256::new();
    hasher.update(buf.as_bytes());
    hex::encode(&hasher.finalize()[..6])
}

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
/// 只有 url / webapp / 加群链接直接外跳；其余节点一律走版本化菜单回调。
pub(crate) fn menu_item_button(
    ctx: &BotRuntimeContext,
    it: &MenuItem,
    hash: &str,
) -> Option<InlineKeyboardButton> {
    let label = menu_node_label(it);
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
            _ => Some(InlineKeyboardButton::callback(label, menu_callback(hash, it.id))),
        },
        _ => Some(InlineKeyboardButton::callback(label, menu_callback(hash, it.id))),
    }
}

fn menu_callback(hash: &str, node_id: i64) -> String {
    format!("m:{hash}:{node_id}")
}

pub(crate) fn menu_rows_for(
    ctx: &BotRuntimeContext,
    items: &[MenuItem],
    hash: &str,
) -> Vec<Vec<InlineKeyboardButton>> {
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut current_slot = i32::MIN;
    for it in items {
        let Some(btn) = menu_item_button(ctx, it, hash) else { continue };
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
#[cfg(test)]
pub(crate) async fn configured_menu_rows(ctx: &BotRuntimeContext) -> Vec<Vec<InlineKeyboardButton>> {
    let all = ctx.engine.storage.list_menu_items().await.unwrap_or_default();
    let hash = menu_hash(&all);
    let roots = menu_items_for_parent(&all, None);
    if roots.is_empty() {
        return Vec::new();
    }
    menu_rows_for(ctx, &roots, &hash)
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

/// /start 主菜单：固定入口 + 编排层根节点，作为 PageView 交给 Telegram 适配器。
pub(crate) async fn start_page(ctx: &BotRuntimeContext) -> PageView {
    let all = ctx.engine.storage.list_menu_items().await.unwrap_or_default();
    let hash = menu_hash(&all);
    let roots = menu_items_for_parent(&all, None);
    let mut rows = start_fixed_rows(ctx);
    rows.extend(menu_rows_for(ctx, &roots, &hash));
    let text = root_welcome_text(ctx).await;
    PageView::from_legacy(text, InlineKeyboardMarkup::new(rows)).with_capability("nav.start")
}

pub(crate) fn menu_back_callback(node: &MenuItem, hash: &str) -> String {
    match node.parent_id {
        Some(pid) => menu_callback(hash, pid),
        None => menu_callback(hash, 0),
    }
}

/// 渲染任意菜单树节点：builtin 动态页 / submenu 自定义子菜单 / 叶子快捷方式。
pub(crate) fn menu_node_text_override(node: &MenuItem, default_text: String) -> String {
    if node.body_text.trim().is_empty() { default_text } else { node.body_text.clone() }
}

fn capability_for_page(page: &str) -> &'static str {
    match page {
        "me_overview" => "me.overview",
        "me_marketing" => "me.marketing",
        "me_bills" => "me.billing",
        "me_recharge" | "me_usdt" => "me.recharge",
        "me_invite" => "me.invite",
        "me_growth" => "me.growth",
        "me_report" => "me.report",
        "me_recall" => "me.recall",
        "me_assets_group" | "me_assets_channel" => "me.assets",
        "help" | "help_search" | "help_index" | "help_admin" | "help_growth" | "help_commands" | "help_announce" => "help.home",
        "earn" => "earn.home",
        "earn_share" => "earn.invite",
        "earn_badge" => "earn.badge",
        "earn_bio" => "earn.bio",
        _ => "menu.tree",
    }
}

fn finish(text: String, kb: InlineKeyboardMarkup, capability: &'static str) -> PageView {
    PageView::from_legacy(text, kb).with_capability(capability)
}

pub(crate) async fn render_menu_node(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    node_id: i64,
) -> Option<PageView> {
    if node_id == 0 {
        return Some(start_page(ctx).await);
    }
    let all = ctx.engine.storage.list_menu_items().await.ok()?;
    let hash = menu_hash(&all);
    let node = all
        .iter()
        .find(|m| m.id == node_id && m.enabled && (m.visibility == "all" || m.visibility == "private"))?;
    let children = menu_items_for_parent(&all, Some(node.id));
    let back_cb = menu_back_callback(node, &hash);
    match node.kind.as_str() {
        "builtin" => {
            let page = node.payload.get("page").and_then(|v| v.as_str()).unwrap_or("");
            let (default_text, dynamic_kb) = render_builtin_page(ctx, uid, display_name, page, &back_cb).await?;
            let text = menu_node_text_override(node, default_text);
            let mut rows = dynamic_kb.inline_keyboard;
            rows.extend(menu_rows_for(ctx, &children, &hash));
            rows.push(vec![InlineKeyboardButton::callback("🔙 返回", back_cb)]);
            Some(finish(text, InlineKeyboardMarkup::new(rows), capability_for_page(page)))
        }
        "submenu" => {
            let text = if node.body_text.trim().is_empty() {
                format!("<b>{}</b>", html_escape(&node.label))
            } else {
                node.body_text.clone()
            };
            let mut rows = menu_rows_for(ctx, &children, &hash);
            rows.push(vec![InlineKeyboardButton::callback("🔙 返回", back_cb)]);
            Some(finish(text, InlineKeyboardMarkup::new(rows), "menu.tree"))
        }
        "hot_keywords" => {
            let (text, kb) = render_hot_page(ctx, HotWindow::DEFAULT).await;
            Some(finish(menu_node_text_override(node, text), kb, "hot.window"))
        }
        "category_list" => {
            let (text, kb) = render_discover_categories(ctx).await;
            Some(finish(menu_node_text_override(node, text), kb, "discover.categories"))
        }
        "ranking_index" => {
            let (text, kb) = render_rank_overview(ctx).await;
            Some(finish(menu_node_text_override(node, text), kb, "ranking.overview"))
        }
        "ranking_board" => {
            let board = node.payload.get("board").and_then(|v| v.as_str()).unwrap_or("");
            let (text, kb) = render_rank_board(ctx, board).await;
            Some(finish(menu_node_text_override(node, text), kb, "ranking.board"))
        }
        "page" => {
            let (text, kb) = render_help_home(ctx).await;
            Some(finish(menu_node_text_override(node, text), kb, "help.home"))
        }
        "action" => {
            let page = match node.payload.get("action").and_then(|v| v.as_str()).unwrap_or("") {
                "me" => Some((render_me_overview(ctx, uid, display_name).await, "me.overview")),
                "earn" => Some((render_earn_home(ctx, uid).await, "earn.home")),
                "group_manage" => Some((render_me_assets(ctx, uid, "group").await, "me.assets")),
                "channel_manage" => Some((render_me_assets(ctx, uid, "channel").await, "me.assets")),
                _ => None,
            };
            page.map(|((text, kb), cap)| finish(menu_node_text_override(node, text), kb, cap))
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
                let mut rows = menu_rows_for(ctx, &children, &hash);
                rows.push(vec![InlineKeyboardButton::callback("🔙 返回", back_cb)]);
                Some(finish(text, InlineKeyboardMarkup::new(rows), "menu.tree"))
            }
        }
    }
}

/// 兼容旧的 menu|me / me|overview 等内部入口：如果树里已有对应内置页节点，优先走可编排的树节点。
pub(crate) async fn try_render_tree_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    page: &str,
) -> Option<PageView> {
    let all = ctx.engine.storage.list_menu_items().await.ok()?;
    let node = all
        .iter()
        .filter(|m| {
            m.enabled && m.kind == "builtin" && m.payload.get("page").and_then(|v| v.as_str()) == Some(page)
        })
        .min_by_key(|m| (m.parent_id.is_some() as u8, m.slot, m.sort, m.id))?;
    render_menu_node(ctx, uid, display_name, node.id).await
}



#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, label: &str) -> MenuItem {
        MenuItem {
            id,
            parent_id: None,
            slot: 0,
            sort: 10,
            label: label.to_string(),
            icon: String::new(),
            body_text: String::new(),
            kind: "submenu".to_string(),
            payload: serde_json::json!({}),
            visibility: "all".to_string(),
            enabled: true,
        }
    }

    #[test]
    fn menu_hash_is_stable_and_changes_when_tree_changes() {
        let a = vec![item(1, "热搜"), item(2, "发现")];
        assert_eq!(menu_hash(&a), menu_hash(&a.clone()));
        let mut b = a.clone();
        b[0].label = "热搜榜".to_string();
        assert_ne!(menu_hash(&a), menu_hash(&b));
        let mut c = a.clone();
        c[1].sort = 20;
        assert_ne!(menu_hash(&a), menu_hash(&c));
    }
}
