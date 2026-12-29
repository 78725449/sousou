//! 品牌解析与 `/start` 提示语（`menu/` 删掉后剩下的两件）。
//!
//! 旧 `crate::menu::` 里除了页面运行时（MenuDoc / v5p / runtime），还装着两个
//! 与页面无关的东西：
//! - `resolve_brand`：**BOT → 绑定 → 菜单 → 品牌**（契约 §4 唯一解析链，直接委托
//!   `sousou_core::menu::resolve_brand`）；
//! - `start_hint_text`：`/start` 的第二条提示（`MenuDoc.start_hint_text` 的话术）。

use crate::brand::Brand;
use crate::context::BotRuntimeContext;

/// 本 BOT 当前生效品牌（解析链唯一实现在 `sousou_core::menu::resolve_brand`）。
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

/// `/start` 的提示语（输入框占位提示）。旧模型取 `MenuDoc.start_hint_text`；
/// MenuDoc 已删（§11 步骤 6），提示语改由品牌字段承载，取不到就空。
pub async fn start_hint_text(ctx: &BotRuntimeContext) -> String {
    let brand = &ctx.brand;
    if brand.name.trim().is_empty() {
        return String::new();
    }
    format!("🔍 在 {} 里直接发关键词搜索", brand.name)
}
