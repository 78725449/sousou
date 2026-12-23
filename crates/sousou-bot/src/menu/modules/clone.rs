use async_trait::async_trait;
use serde_json::{json, Value};
use sousou_core::*;

use crate::menu::registry::{page_open_action, page_plan, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

pub struct CloneModule;

static META: ModuleMeta = ModuleMeta {
    key: "clone",
    title: "克隆机器人",
    theme: "clone",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

#[async_trait]
impl CapabilityModule for CloneModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![
            page_open_action(&META, "clone.bot", "克隆机器人"),
            crate::menu::registry::run_action(&META, "bot.clone", "克隆机器人", json!({})),
        ]
    }

    fn default_actions(&self) -> Vec<ActionRef> {
        vec![ActionRef::open_page("xclone", "clone", "clone.bot")]
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        let mut p = PageDoc::new("clone.bot", "克隆机器人");
        p.scope_theme = Some("clone".into());
        vec![p]
    }

    fn default_placements(&self) -> Vec<PlacementNode> {
        let mut n = PlacementNode::new("rclone", ROOT_PAGE_KEY, "克隆机器人");
        n.icon = "🤖".into();
        n.slot = 4;
        n.order = 10;
        n.action_key = Some("xclone".into());
        vec![n]
    }

    async fn render_page(
        &self,
        cx: &ModuleContext,
        page_key: &str,
        _params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        if page_key != "clone.bot" {
            return Err(ModuleError(format!("unknown clone page {page_key}")));
        }
        Ok(page_plan(crate::pages::render_me_clone_bot(&cx.ctx)))
    }
}
