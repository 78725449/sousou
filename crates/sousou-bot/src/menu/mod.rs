//! Menu orchestration v5 runtime facade.
//!
//! Only one rendering path exists: persisted MenuDoc + OrchestrationCatalog +
//! ActionRegistry -> PageView. No module/capability mapping is consulted here.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::actions::ActionRegistry;
use crate::context::BotRuntimeContext;
use crate::page_view::PageView;
use sousou_core::action::{EntryTarget, OrchestrationCatalog};
use sousou_core::menu::contract::MenuDoc;

pub mod resolver;
pub mod v5_runtime;
pub(crate) mod v5_vars;

pub use resolver::{MenuMode, resolve_brand, resolve_effective_menu};

pub fn action_registry() -> &'static ActionRegistry {
    crate::compose::registry()
}

/// Cached process-wide orchestration catalog.
///
/// `features::catalog` clones every `ActionDef`, rebuilds entrypoints and
/// aggregates the 7 feature variable sets, so it must not run per render.
pub fn catalog() -> &'static OrchestrationCatalog {
    static CATALOG: OnceLock<OrchestrationCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| crate::features::catalog(action_registry()))
}

fn start_page_id() -> Option<String> {
    let spec = crate::commands::find_for_scope("start", crate::commands::CommandScope::Private)?;
    match spec.target() {
        EntryTarget::Page { page_id } => Some(page_id.to_string()),
        _ => None,
    }
}

async fn render_doc_page(
    ctx: &BotRuntimeContext,
    doc: &MenuDoc,
    page_id: &str,
    uid: i64,
    display_name: &str,
) -> Option<PageView> {
    render_doc_page_with_state(ctx, doc, page_id, uid, display_name, None, &BTreeMap::new()).await
}

async fn render_doc_page_with_state(
    ctx: &BotRuntimeContext,
    doc: &MenuDoc,
    page_id: &str,
    uid: i64,
    display_name: &str,
    chat_id: Option<i64>,
    runtime_inputs: &BTreeMap<String, BTreeMap<String, serde_json::Value>>,
) -> Option<PageView> {
    let catalog = catalog();
    v5_runtime::render_page_with_state(
        ctx, doc, catalog, action_registry(), page_id, uid, display_name, chat_id, runtime_inputs,
    )
    .await
    .ok()
}

pub(crate) async fn start_hint_text(ctx: &BotRuntimeContext) -> String {
    let effective = resolve_effective_menu(ctx, MenuMode::Published).await;
    crate::body_vars::resolve_template_owned(&effective.doc.start_hint_text, &ctx.brand, &BTreeMap::new())
}

/// `/start` root menu: persisted page `cmd:bot:start`, rendered by v5 runtime.
pub(crate) async fn start_page_for(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let effective = resolve_effective_menu(ctx, MenuMode::Published).await;
    let Some(page_id) = start_page_id() else { return PageView::new("", "菜单尚未配置。"); };
    render_doc_page(ctx, &effective.doc, &page_id, uid, "")
        .await
        .unwrap_or_else(|| PageView::new("", "菜单尚未配置。"))
}

/// 渲染一页编排页面（页面必须是已保存的 v5 PageDoc）。
pub async fn render_menu_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    page_id: &str,
    _view: Option<&serde_json::Value>,
) -> Option<PageView> {
    let effective = resolve_effective_menu(ctx, MenuMode::Published).await;
    render_doc_page(ctx, &effective.doc, page_id, uid, display_name).await
}

/// 渲染页面并保留具体错误（结果区溢出、输入非法等需要向调用方报告）。
pub async fn render_menu_page_result(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    page_id: &str,
    chat_id: Option<i64>,
    runtime_inputs: &BTreeMap<String, BTreeMap<String, serde_json::Value>>,
) -> Result<PageView, String> {
    let effective = resolve_effective_menu(ctx, MenuMode::Published).await;
    let catalog = catalog();
    v5_runtime::render_page_with_state(
        ctx, &effective.doc, catalog, action_registry(), page_id, uid, display_name, chat_id, runtime_inputs,
    ).await
}

/// 按斜杠命令名找到其 Page 入口并渲染。
pub async fn render_menu_page_in_chat(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    page_id: &str,
    chat_id: Option<i64>,
    runtime_inputs: &BTreeMap<String, BTreeMap<String, serde_json::Value>>,
) -> Option<PageView> {
    render_menu_page_result(ctx, uid, display_name, page_id, chat_id, runtime_inputs).await.ok()
}

pub async fn render_menu_command_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    command: &str,
) -> Option<PageView> {
    let spec = crate::commands::find_for_scope(command, crate::commands::CommandScope::Private)?;
    let EntryTarget::Page { page_id } = spec.target() else { return None; };
    let effective = resolve_effective_menu(ctx, MenuMode::Published).await;
    render_doc_page(ctx, &effective.doc, page_id.as_str(), uid, display_name).await
}

pub async fn preview_root_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    mode: MenuMode,
) -> PageView {
    let effective = resolve_effective_menu(ctx, mode).await;
    let Some(page_id) = start_page_id() else { return PageView::new("", "菜单尚未配置。"); };
    render_doc_page(ctx, &effective.doc, &page_id, uid, "").await
        .unwrap_or_else(|| PageView::new("", "菜单尚未配置。"))
}

