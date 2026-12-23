use async_trait::async_trait;
use serde_json::{json, Value};
use sousou_core::*;

use crate::menu::registry::{page_open_action, page_plan, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

pub struct HotModule;

static META: ModuleMeta = ModuleMeta {
    key: "hot",
    title: "热搜",
    theme: "hot",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

#[async_trait]
impl CapabilityModule for HotModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![
            page_open_action(&META, "hot", "热搜榜"),
            crate::menu::registry::run_action(&META, "hot.window", "热搜 · 今天", json!({"args":"today"})),
            crate::menu::registry::run_action(&META, "hot.window", "热搜 · 近三天", json!({"args":"3d"})),
            crate::menu::registry::run_action(&META, "hot.window", "热搜 · 近七天", json!({"args":"7d"})),
            crate::menu::registry::run_action(&META, "hot.window", "热搜 · 近一月", json!({"args":"30d"})),
            crate::menu::registry::run_action(&META, "hot.window", "热搜 · 近三月", json!({"args":"90d"})),
        ]
    }

    fn default_actions(&self) -> Vec<ActionRef> {
        vec![ActionRef::open_page("xhot", "hot", "hot")]
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        let mut p = PageDoc::new("hot", "热搜榜");
        p.scope_theme = Some("hot".into());
        p.allowed_variables = vec!["时间窗".into(), "热搜词列表".into()];
        vec![p]
    }

    fn default_placements(&self) -> Vec<PlacementNode> {
        let mut n = PlacementNode::new("rhot", ROOT_PAGE_KEY, "热搜");
        n.icon = "🔥".into();
        n.slot = 0;
        n.order = 10;
        n.action_key = Some("xhot".into());
        vec![n]
    }

    async fn render_page(
        &self,
        cx: &ModuleContext,
        page_key: &str,
        params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        if page_key != "hot" {
            return Err(ModuleError(format!("unknown hot page {page_key}")));
        }
        let code = params.get("window").and_then(|v| v.as_str()).unwrap_or("3d");
        let window = HotWindow::from_code(code).unwrap_or(HotWindow::DEFAULT);
        Ok(page_plan(crate::pages::render_hot_page(&cx.ctx, window).await))
    }

    async fn handle_action(
        &self,
        _cx: &ModuleContext,
        _action: &ActionRef,
        _args: &ActionArgs,
    ) -> std::result::Result<ActionOutcome, ModuleError> {
        Err(ModuleError("hot actions are opened by router".into()))
    }
}
