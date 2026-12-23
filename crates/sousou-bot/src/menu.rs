//! 菜单树渲染：`menu_items` 是 Bot 静态导航的唯一来源。
//! 渲染器只读取菜单树并产出 `PageView`，不直接拼 Telegram 键盘。
//! 对外回调统一为 `m:<menu_hash>:<node_id>`；菜单树一变，旧按钮自然失效。

use crate::handlers::{html_escape, BotRuntimeContext};
use crate::page_view::{menu_callback, ButtonSpec, PageView};
use crate::pages::{
    render_builtin_page, render_discover_categories, render_earn_home, render_hot_page,
    render_help_home, render_me_assets, render_me_overview, render_rank_board, render_rank_overview,
};
use sha2::{Digest, Sha256};
use sousou_core::*;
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

pub(crate) fn menu_node_label(ctx: &BotRuntimeContext, it: &MenuItem) -> String {
    let label = ctx.brand.expand(&it.label);
    if it.icon.trim().is_empty() {
        label
    } else {
        format!("{} {}", it.icon, label)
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

/// 把菜单树节点映射成适配器无关的按钮。
/// 只有 url / webapp / 加群链接直接外跳；其余节点一律走版本化菜单回调。
pub(crate) fn menu_item_button(
    ctx: &BotRuntimeContext,
    it: &MenuItem,
    hash: &str,
) -> Option<ButtonSpec> {
    let label = menu_node_label(ctx, it);
    let button = match it.kind.as_str() {
        "url" => {
            let raw = it.payload.get("url").and_then(|v| v.as_str()).unwrap_or("");
            Url::parse(raw).ok().map(|_| ButtonSpec::url(label.clone(), raw))
        }
        "webapp" => {
            let raw = it.payload.get("url").and_then(|v| v.as_str()).unwrap_or("");
            Url::parse(raw).ok().map(|_| ButtonSpec::webapp(label.clone(), raw))
        }
        "capability" => {
            let cap = it.payload.get("capability").and_then(|v| v.as_str()).unwrap_or("");
            let args = it.payload.get("args").and_then(|v| v.as_str()).unwrap_or("");
            if cap.is_empty() {
                None
            } else {
                Some(ButtonSpec::callback(
                    label.clone(),
                    crate::page_view::action_callback(cap, args),
                ))
            }
        }
        "action" => match it.payload.get("action").and_then(|v| v.as_str()).unwrap_or("") {
            "add_to_group" => {
                let raw = format!("https://t.me/{}?startgroup=add", ctx.endpoint.username);
                Url::parse(&raw).ok().map(|_| ButtonSpec::url(label.clone(), raw))
            }
            "add_to_channel" => {
                let raw = format!("https://t.me/{}?startchannel=add", ctx.endpoint.username);
                Url::parse(&raw).ok().map(|_| ButtonSpec::url(label.clone(), raw))
            }
            _ => Some(ButtonSpec::callback(label, menu_callback(hash, it.id))),
        },
        _ => Some(ButtonSpec::callback(label, menu_callback(hash, it.id))),
    }?;
    Some(button.with_node_id(it.id))
}

/// 克隆入口节点（内置克隆页 / bot.clone 能力）：
/// 系统级 BOT 直接打开克隆页；用户克隆 BOT 在交付层改写为主 BOT `/start <clone_token>` 深链。
pub(crate) fn is_clone_entry_node(it: &MenuItem) -> bool {
    (it.kind == "builtin"
        && it.payload.get("page").and_then(|v| v.as_str()) == Some(crate::sub_bot::CLONE_BOT_PAGE))
        || (it.kind == "capability"
            && it.payload.get("capability").and_then(|v| v.as_str()) == Some("bot.clone"))
}

pub(crate) fn menu_rows_for(
    ctx: &BotRuntimeContext,
    items: &[MenuItem],
    hash: &str,
) -> Vec<Vec<ButtonSpec>> {
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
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
pub(crate) async fn configured_menu_rows(ctx: &BotRuntimeContext) -> Vec<Vec<ButtonSpec>> {
    let all = ctx.engine.storage.list_menu_items().await.unwrap_or_default();
    let hash = menu_hash(&all);
    let roots = menu_items_for_parent(&all, None);
    if roots.is_empty() {
        return Vec::new();
    }
    menu_rows_for(ctx, &roots, &hash)
}

pub(crate) async fn root_welcome_templates(ctx: &BotRuntimeContext) -> (String, String) {
    let default = crate::body_vars::default_template("root").unwrap_or_default().to_string();
    let custom = ctx
        .engine
        .storage
        .get_setting("bot_menu_root_text")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .filter(|s| !s.trim().is_empty());
    let effective = custom.unwrap_or_else(|| default.clone());
    (default, effective)
}

pub(crate) async fn root_welcome_text(ctx: &BotRuntimeContext) -> String {
    let (_, effective) = root_welcome_templates(ctx).await;
    crate::body_vars::resolve_template(&effective, &ctx.brand, &std::collections::BTreeMap::new())
}

/// /start 第二条消息（带 ReplyKeyboardMarkup 的提示语）的默认/生效模板。
pub(crate) async fn start_hint_templates(ctx: &BotRuntimeContext) -> (String, String) {
    let default = crate::body_vars::default_template("start_hint").unwrap_or_default().to_string();
    let custom = ctx
        .engine
        .storage
        .get_setting("bot_menu_start_hint")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .filter(|s| !s.trim().is_empty());
    let effective = custom.unwrap_or_else(|| default.clone());
    (default, effective)
}

pub(crate) async fn start_hint_text(ctx: &BotRuntimeContext) -> String {
    let (_, effective) = start_hint_templates(ctx).await;
    crate::body_vars::resolve_template(&effective, &ctx.brand, &std::collections::BTreeMap::new())
}

/// /start 主菜单：仅编排层根节点（对齐 SOSO 8 入口），作为 PageView 交给 Telegram 适配器。
pub(crate) async fn start_page(ctx: &BotRuntimeContext) -> PageView {
    let all = ctx.engine.storage.list_menu_items().await.unwrap_or_default();
    let hash = menu_hash(&all);
    let roots = menu_items_for_parent(&all, None);
    // 根菜单严格由 menu_items 树渲染（SOSO 采集版 8 个入口 + 最后一行克隆机器人），不再拼接固定入口行。
    let rows = menu_rows_for(ctx, &roots, &hash);
    let text = root_welcome_text(ctx).await;
    PageView::new("", text).with_capability("nav.start").with_rows(rows)
}

pub(crate) fn menu_back_callback(node: &MenuItem, hash: &str) -> String {
    match node.parent_id {
        Some(pid) => menu_callback(hash, pid),
        None => menu_callback(hash, 0),
    }
}

/// 渲染任意菜单树节点：builtin 动态页 / submenu 自定义子菜单 / 叶子快捷方式。
/// 把节点正文覆盖（模板）写回 PageView.body_template，再统一按 token 模板重新渲染正文；
/// 这样动态变量由页面渲染器提供、文案覆盖只改模板，不再整段覆盖动态数据。
fn apply_node_body_template(ctx: &BotRuntimeContext, node: &MenuItem, page: &mut PageView) {
    if let Some(meta) = page.body_template.as_mut() {
        if !node.body_text.trim().is_empty() {
            meta.template = node.body_text.trim().to_string();
        }
        page.body = crate::body_vars::resolve_template(&meta.template, &ctx.brand, &meta.vars);
    } else if !node.body_text.trim().is_empty() {
        page.body = crate::body_vars::resolve_template(
            &node.body_text,
            &ctx.brand,
            &std::collections::BTreeMap::new(),
        );
    }
}

fn submenu_page_template(ctx: &BotRuntimeContext, node: &MenuItem) -> (String, String, std::collections::BTreeMap<&'static str, String>) {
    let default_tpl = crate::body_vars::default_template("submenu")
        .unwrap_or_default()
        .to_string();
    let mut vars: std::collections::BTreeMap<&'static str, String> = std::collections::BTreeMap::new();
    vars.insert("按钮名", html_escape(&ctx.brand.expand(&node.label)));
    let effective = if node.body_text.trim().is_empty() {
        default_tpl.clone()
    } else {
        node.body_text.trim().to_string()
    };
    (default_tpl, effective, vars)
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
        "me_clone_bot" => "bot.clone",
        "help" | "help_search" | "help_index" | "help_admin" | "help_growth" | "help_commands" | "help_announce" => "help.home",
        "earn" => "earn.home",
        "earn_share" => "earn.invite",
        "earn_badge" => "earn.badge",
        "earn_bio" => "earn.bio",
        "earn_follow" => "earn.follow",
        _ => "menu.tree",
    }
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
    // 用户克隆 BOT 不能直接打开克隆页；合法入口在交付层改写为主 BOT 深链。
    if ctx.owner_tg_uid.is_some() && is_clone_entry_node(node) {
        return None;
    }
    let children = menu_items_for_parent(&all, Some(node.id));
    let back_cb = menu_back_callback(node, &hash);
    match node.kind.as_str() {
        "builtin" => {
            let page_name = node.payload.get("page").and_then(|v| v.as_str()).unwrap_or("");
            let mut page = render_builtin_page(ctx, uid, display_name, page_name, &back_cb).await?;
            apply_node_body_template(ctx, node, &mut page);
            page.capability = Some(capability_for_page(page_name));
            page.rows.extend(menu_rows_for(ctx, &children, &hash));
            page.push_row(vec![ButtonSpec::callback("🔙 返回", back_cb)]);
            Some(page)
        }
        "submenu" => {
            let (default_tpl, effective, vars) = submenu_page_template(ctx, node);
            let body = crate::body_vars::resolve_template(&effective, &ctx.brand, &vars);
            let mut page = PageView::new("", body).with_capability("menu.tree");
            page.body_template = Some(crate::page_view::BodyTemplateMeta {
                key: "submenu",
                default_template: default_tpl,
                template: effective,
                vars,
            });
            page.rows = menu_rows_for(ctx, &children, &hash);
            page.push_row(vec![ButtonSpec::callback("🔙 返回", back_cb)]);
            Some(page)
        }
        "hot_keywords" => {
            let mut page = render_hot_page(ctx, HotWindow::DEFAULT).await;
            apply_node_body_template(ctx, node, &mut page);
            Some(page)
        }
        "category_list" => {
            let mut page = render_discover_categories(ctx, uid, 0).await;
            apply_node_body_template(ctx, node, &mut page);
            Some(page)
        }
        "ranking_index" => {
            let mut page = render_rank_overview(ctx).await;
            apply_node_body_template(ctx, node, &mut page);
            Some(page)
        }
        "ranking_board" => {
            let board = node.payload.get("board").and_then(|v| v.as_str()).unwrap_or("");
            let mut page = render_rank_board(ctx, board).await;
            apply_node_body_template(ctx, node, &mut page);
            Some(page)
        }
        // 临时兜底：历史 `page` 节点（迁移 0060 已转为 builtin/help；新建不再允许 kind=page）。
        "page" => {
            let mut page = render_help_home(ctx).await;
            apply_node_body_template(ctx, node, &mut page);
            Some(page)
        }
        "action" => {
            let mut page = match node.payload.get("action").and_then(|v| v.as_str()).unwrap_or("") {
                "me" => Some(render_me_overview(ctx, uid, display_name).await),
                "earn" => Some(render_earn_home(ctx, uid).await),
                "group_manage" => Some(render_me_assets(ctx, uid, "group").await),
                "channel_manage" => Some(render_me_assets(ctx, uid, "channel").await),
                _ => None,
            }?;
            apply_node_body_template(ctx, node, &mut page);
            Some(page)
        }
        _ => {
            if children.is_empty() {
                None
            } else {
                let (default_tpl, effective, vars) = submenu_page_template(ctx, node);
                let body = crate::body_vars::resolve_template(&effective, &ctx.brand, &vars);
                let mut page = PageView::new("", body).with_capability("menu.tree");
                page.body_template = Some(crate::page_view::BodyTemplateMeta {
                    key: "submenu",
                    default_template: default_tpl,
                    template: effective,
                    vars,
                });
                page.rows = menu_rows_for(ctx, &children, &hash);
                page.push_row(vec![ButtonSpec::callback("🔙 返回", back_cb)]);
                Some(page)
            }
        }
    }
}

/// 内置页兜底入口：如果树里已有对应内置页节点，优先走可编排的树节点。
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
    fn clone_entry_node_is_recognized_for_redirect() {
        let mut clone = item(9, "克隆机器人");
        clone.kind = "builtin".to_string();
        clone.payload = serde_json::json!({"page": "me_clone_bot"});
        assert!(is_clone_entry_node(&clone));
        let mut clone_cap = item(11, "克隆机器人能力");
        clone_cap.kind = "capability".to_string();
        clone_cap.payload = serde_json::json!({"capability": "bot.clone"});
        assert!(is_clone_entry_node(&clone_cap));
        let mut other = item(10, "我的");
        other.kind = "builtin".to_string();
        other.payload = serde_json::json!({"page": "me_overview"});
        assert!(!is_clone_entry_node(&other));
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

