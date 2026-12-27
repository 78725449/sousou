//! Resolve the effective v5 MenuDoc + brand for a BOT instance.
//!
//! 「一个菜单 = 一个品牌」。解析链：**BOT → 绑定 → 菜单 → 品牌**
//! - 系统 BOT：`bot_menu_bindings[自己的 username]` → 该菜单；
//! - 克隆 BOT：父系统 BOT 的绑定（继承父菜单）；
//! - 都没绑定：`list_menus()` 第一条（最早创建的菜单 = 主菜单），`is_fallback = true`；
//! - 一条菜单都没有：`MenuDoc::default()` + `Brand::default()`。
//!
//! 预览/模拟可以 `ctx.pinned_menu_id = Some(id)` 直接固定渲染某个菜单（忽略绑定）。
//! No menu is synthesized in code.

use serde_json::Value;
use sousou_core::menu::contract::MenuDoc;
use sousou_core::menu::store::Menu;

use crate::brand::Brand;
use crate::context::BotRuntimeContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuMode { Draft, Published }

#[derive(Debug, Clone)]
pub struct EffectiveMenu {
    /// 菜单归属的系统 BOT（绑定 owner）；未绑定时是主 BOT 用户名。
    pub owner_system_bot: String,
    /// 命中的菜单 id（没有任何菜单时为 `None`）。
    pub menu_id: Option<i64>,
    /// 命中菜单的已发布版本号。
    pub revision: Option<i32>,
    pub doc: MenuDoc,
    /// `菜单.brand()`：品牌名 / 官方频道 / 菜单按钮文案。
    pub brand: Brand,
    pub is_fallback: bool,
}

fn parse_doc(value: Option<&Value>) -> Option<MenuDoc> {
    let v = value?;
    if !v.is_object() || v.as_object().is_some_and(|m| m.is_empty()) { return None; }
    if v.get("schema_version").and_then(Value::as_u64) != Some(5) { return None; }
    serde_json::from_value::<MenuDoc>(v.clone()).ok()
}

async fn main_system_bot(ctx: &BotRuntimeContext) -> String {
    if let Some(first) = ctx.env_bot_usernames.iter().map(|u| u.trim().trim_start_matches('@')).find(|u| !u.is_empty()) {
        return first.to_ascii_lowercase();
    }
    if let Ok(system_bots) = ctx.engine.storage.list_system_bots().await {
        if let Some(first) = system_bots.first() {
            return first.bot_username.to_ascii_lowercase();
        }
    }
    ctx.endpoint.username.trim().trim_start_matches('@').to_ascii_lowercase()
}

async fn is_system_bot(ctx: &BotRuntimeContext, username: &str) -> bool {
    let key = username.trim().trim_start_matches('@').to_ascii_lowercase();
    if key.is_empty() { return false; }
    if ctx.env_bot_usernames.iter().any(|u| u.trim().trim_start_matches('@').eq_ignore_ascii_case(&key)) { return true; }
    match ctx.engine.storage.get_bot_instance(&key).await {
        Ok(Some(inst)) => inst.owner_tg_uid.is_none(),
        _ => false,
    }
}

/// 按 mode 解析菜单行的 doc：`Published` 只认 `published_doc`；
/// `Draft` 认 `draft_doc`，无效再回退 `published_doc`。
fn parse_menu_doc(menu: &Menu, mode: MenuMode) -> Option<MenuDoc> {
    match mode {
        MenuMode::Published => parse_doc(menu.published_doc.as_ref()),
        MenuMode::Draft => parse_doc(Some(&menu.draft_doc))
            .or_else(|| parse_doc(menu.published_doc.as_ref())),
    }
}

/// 命中菜单 → (doc, revision, brand, menu_id)。doc 无效返回 `None`。
fn effective_from_menu(menu: &Menu, mode: MenuMode) -> Option<(MenuDoc, Option<i32>, Brand, i64)> {
    let doc = parse_menu_doc(menu, mode)?;
    Some((doc, menu.published_revision_no, menu.brand(), menu.id))
}

/// 第一条菜单（最早创建的菜单 = 主菜单）；没有任何菜单时 `None`。
async fn first_menu(ctx: &BotRuntimeContext) -> Option<Menu> {
    ctx.engine.storage.list_menus().await.ok().and_then(|menus| menus.into_iter().next())
}

/// 该 BOT 的菜单归属解析链：pinned → 自己的绑定（系统 BOT）/ 父的绑定（克隆 BOT）
/// → 主 BOT 的绑定 → 第一条菜单（兜底）。
async fn candidate_menu(ctx: &BotRuntimeContext, owner_self: &str, main: &str) -> Option<Menu> {
    // 预览/模拟：固定渲染指定菜单，忽略绑定。
    if let Some(menu_id) = ctx.pinned_menu_id {
        return ctx.engine.storage.get_menu(menu_id).await.ok().flatten();
    }
    // 归属的系统 BOT：系统 BOT 是自己；克隆 BOT 是父系统 BOT（无效则主 BOT）。
    let owner = if ctx.owner_tg_uid.is_none() {
        owner_self.to_string()
    } else {
        let parent = ctx
            .engine
            .storage
            .get_bot_instance(owner_self)
            .await
            .ok()
            .flatten()
            .and_then(|i| i.parent_bot_username);
        match parent {
            Some(p) if is_system_bot(ctx, &p).await => p.trim().trim_start_matches('@').to_ascii_lowercase(),
            _ => main.to_string(),
        }
    };
    // owner 绑定 → 菜单；未绑定则回退主 BOT 的绑定（仅当 owner 不是主 BOT）。
    let mut owners = vec![owner];
    if owners[0] != main {
        owners.push(main.to_string());
    }
    for key in &owners {
        if let Ok(Some(menu_id)) = ctx.engine.storage.get_bot_menu_binding(key).await {
            if let Some(menu) = ctx.engine.storage.get_menu(menu_id).await.ok().flatten() {
                return Some(menu);
            }
        }
    }
    // 无绑定 → 最早创建的菜单（主菜单）。
    first_menu(ctx).await
}

pub async fn resolve_effective_menu(ctx: &BotRuntimeContext, mode: MenuMode) -> EffectiveMenu {
    let owner_self = ctx.endpoint.username.trim().trim_start_matches('@').to_ascii_lowercase();
    let main = main_system_bot(ctx).await;
    let owner = if ctx.owner_tg_uid.is_none() { owner_self.clone() } else { main.clone() };
    let candidate = candidate_menu(ctx, &owner_self, &main).await;

    // a) 候选菜单按 mode 解析成功 → 直接生效。
    if let Some(menu) = &candidate {
        if let Some((doc, revision, brand, menu_id)) = effective_from_menu(menu, mode) {
            return EffectiveMenu {
                owner_system_bot: owner,
                menu_id: Some(menu_id),
                revision,
                doc,
                brand,
                is_fallback: false,
            };
        }
    }

    // b) 候选 doc 无效且候选不是主菜单 → 回退主菜单（第一条）同 mode 解析。
    if let Some(main_menu) = first_menu(ctx).await {
        if candidate.as_ref().map(|m| m.id) != Some(main_menu.id) {
            if let Some((doc, revision, brand, menu_id)) = effective_from_menu(&main_menu, mode) {
                return EffectiveMenu {
                    owner_system_bot: main,
                    menu_id: Some(menu_id),
                    revision,
                    doc,
                    brand,
                    is_fallback: true,
                };
            }
        }
    }

    // c) 都没有：空 MenuDoc + 候选菜单的品牌（没有菜单则 Brand::default()）。
    EffectiveMenu {
        owner_system_bot: owner,
        menu_id: candidate.as_ref().map(|m| m.id),
        revision: None,
        doc: MenuDoc::default(),
        brand: candidate.as_ref().map(|m| m.brand()).unwrap_or_default(),
        is_fallback: true,
    }
}

/// 本 BOT 当前生效品牌：`resolve_effective_menu(ctx, Published).brand`。
/// 预览/模拟传 `ctx.pinned_menu_id = Some(menu_id)` 即取该菜单的品牌。
pub async fn resolve_brand(ctx: &BotRuntimeContext) -> Brand {
    resolve_effective_menu(ctx, MenuMode::Published).await.brand
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_v5_docs_are_accepted() {
        assert!(parse_doc(Some(&serde_json::json!({"schema_version": 4, "pages": {}, "nodes": []}))).is_none());
        assert!(parse_doc(Some(&serde_json::json!({"schema_version": 5, "pages": {}, "buttons": []}))).is_some());
    }

    #[test]
    fn empty_or_non_object_docs_are_rejected() {
        assert!(parse_doc(None).is_none());
        assert!(parse_doc(Some(&serde_json::json!({}))).is_none());
        assert!(parse_doc(Some(&serde_json::json!("v5"))).is_none());
    }

    #[test]
    fn published_mode_never_reads_draft_doc() {
        let now = chrono::Utc::now();
        let v5 = serde_json::json!({"schema_version": 5, "pages": {}, "buttons": []});
        let menu = Menu {
            id: 7,
            brand_name: "星链".into(),
            official_channel: "@x".into(),
            menu_button: "{品牌}发现".into(),
            draft_doc: v5.clone(),
            published_revision_id: None,
            published_revision_no: None,
            published_doc: None,
            created_at: now,
            updated_by: None,
            updated_at: now,
        };
        // Draft 认 draft_doc；Published 只认 published_doc（未发布 → 无 doc）。
        assert_eq!(menu.brand().name, "星链");
        assert!(parse_menu_doc(&menu, MenuMode::Draft).is_some());
        assert!(parse_menu_doc(&menu, MenuMode::Published).is_none());
    }
}
