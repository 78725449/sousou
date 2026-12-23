//! Menu orchestration v3 runtime facade.
//! Resolver + registry + BotSurfaceAdapter are the only menu implementation.

use crate::handlers::BotRuntimeContext;
use crate::page_view::PageView;

pub mod blocks;
pub mod defaults;
pub mod registry;
pub mod resolver;
pub mod router;
pub mod surface_bot;

/// `/start` second message hint (global sender hint, not a menu document field).
pub(crate) async fn start_hint_templates(ctx: &BotRuntimeContext) -> (String, String) {
    let default = crate::body_vars::default_template("start_hint")
        .unwrap_or_default()
        .to_string();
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

/// `/start` root menu (v3): resolved per system bot / clone parent, rendered by BotSurfaceAdapter.
pub(crate) async fn start_page_for(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let effective = resolver::resolve_effective_menu(ctx, resolver::MenuMode::Published).await;
    surface_bot::render_root(ctx, uid, &effective)
}

#[cfg(test)]
pub(crate) async fn start_page(ctx: &BotRuntimeContext) -> PageView {
    start_page_for(ctx, 0).await
}

pub async fn preview_root_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    mode: resolver::MenuMode,
) -> PageView {
    let effective = resolver::resolve_effective_menu(ctx, mode).await;
    surface_bot::render_root(ctx, uid, &effective)
}

pub async fn preview_internal_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    page_key: &str,
    mode: resolver::MenuMode,
) -> PageView {
    let effective = resolver::resolve_effective_menu(ctx, mode).await;
    surface_bot::render_internal_page(ctx, uid, &effective, page_key)
}
