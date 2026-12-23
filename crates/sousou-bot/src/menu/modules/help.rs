use async_trait::async_trait;
use serde_json::Value;
use sousou_core::*;

use crate::menu::registry::{page_open_action, page_plan, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

pub struct HelpModule;

static META: ModuleMeta = ModuleMeta {
    key: "help",
    title: "帮助",
    theme: "help",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

fn page(key: &str, title: &str) -> PageDoc {
    let mut p = PageDoc::new(key, title);
    p.scope_theme = Some("help".into());
    p
}

#[async_trait]
impl CapabilityModule for HelpModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn actions(&self) -> Vec<ActionSpec> {
        [
            ("help.home", "帮助 · 首页"),
            ("help.search", "搜索教程"),
            ("help.index", "收录教程"),
            ("help.admin", "群主管理"),
            ("help.growth", "增长曝光"),
            ("help.commands", "常用命令"),
            ("help.announce", "官方公告"),
        ]
        .into_iter()
        .map(|(k, t)| page_open_action(&META, k, t))
        .collect()
    }

    fn default_actions(&self) -> Vec<ActionRef> {
        vec![ActionRef::open_page("xhelp", "help", "help.home")]
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        [
            ("help.home", "帮助 · 首页"),
            ("help.search", "搜索教程"),
            ("help.index", "收录教程"),
            ("help.admin", "群主管理"),
            ("help.growth", "增长曝光"),
            ("help.commands", "常用命令"),
            ("help.announce", "官方公告"),
        ]
        .into_iter()
        .map(|(k, t)| page(k, t))
        .collect()
    }

    fn default_placements(&self) -> Vec<PlacementNode> {
        let mut n = PlacementNode::new("rhelp", ROOT_PAGE_KEY, "帮助");
        n.icon = "🤝".into();
        n.slot = 2;
        n.order = 10;
        n.action_key = Some("xhelp".into());
        vec![n]
    }

    async fn render_page(
        &self,
        cx: &ModuleContext,
        page_key: &str,
        _params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        let p = match page_key {
            "help.home" => crate::pages::render_help_home(&cx.ctx).await,
            "help.search" => crate::pages::render_help_search(&cx.ctx).await,
            "help.index" => crate::pages::render_help_index(&cx.ctx),
            "help.admin" => crate::pages::render_help_admin(),
            "help.growth" => crate::pages::render_help_growth(&cx.ctx),
            "help.commands" => crate::pages::render_help_commands(&cx.ctx),
            "help.announce" => crate::pages::render_help_announce(&cx.ctx),
            _ => return Err(ModuleError(format!("unknown help page {page_key}"))),
        };
        Ok(page_plan(p))
    }
}
