//! 运行时菜单解析（`BotRuntimeContext` → `sousou_core::menu::resolve` 的薄适配）。
//!
//! 「菜单 = 品牌」的唯一解析链在 `sousou_core::menu::resolve`（契约 §1 / §4）：
//! **BOT → 绑定 → 菜单 → 品牌**。运行时 / `brand::brand_for_bot` / 后台 BOT 列表
//! 共用同一规则，本文件不再保留私有候选链。

pub use sousou_core::menu::{EffectiveMenu, MenuMode};

use crate::brand::Brand;
use crate::context::BotRuntimeContext;

/// 本 BOT 的生效菜单（`ctx.pinned_menu_id = Some(id)` = 预览/模拟固定该菜单）。
pub async fn resolve_effective_menu(ctx: &BotRuntimeContext, mode: MenuMode) -> EffectiveMenu {
    sousou_core::menu::resolve_effective_menu(
        ctx.engine.storage.as_ref(),
        &ctx.endpoint.username,
        ctx.owner_tg_uid,
        &ctx.env_bot_usernames,
        ctx.pinned_menu_id,
        mode,
    )
    .await
}

/// 本 BOT 当前生效品牌：解析链候选菜单的品牌（与 doc 是否已发布无关）。
pub async fn resolve_brand(ctx: &BotRuntimeContext) -> Brand {
    sousou_core::menu::resolve_brand(
        ctx.engine.storage.as_ref(),
        &ctx.endpoint.username,
        ctx.owner_tg_uid,
        &ctx.env_bot_usernames,
        ctx.pinned_menu_id,
    )
    .await
}
