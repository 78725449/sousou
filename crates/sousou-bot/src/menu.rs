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

/// `/start` 第二条提示消息模板：唯一来源是当前生效 `MenuDoc.start_hint_text`，
/// 留空回退内置 `start_hint`。不再读取旧全局 setting。
pub fn start_hint_templates_for(doc: &sousou_core::MenuDoc) -> (String, String) {
    let default = crate::body_vars::default_template("start_hint")
        .unwrap_or_default()
        .to_string();
    let custom = doc.start_hint_text.trim();
    let effective = if custom.is_empty() {
        default.clone()
    } else {
        custom.to_string()
    };
    (default, effective)
}

pub(crate) async fn start_hint_text(ctx: &BotRuntimeContext) -> String {
    let effective = resolver::resolve_effective_menu(ctx, resolver::MenuMode::Published).await;
    let (_, hint_tpl) = start_hint_templates_for(&effective.doc);
    crate::body_vars::resolve_template_owned(&hint_tpl, &ctx.brand, &std::collections::BTreeMap::new())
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
