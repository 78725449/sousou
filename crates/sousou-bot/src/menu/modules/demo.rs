use async_trait::async_trait;
use serde_json::Value;
use sousou_core::*;

use crate::menu::registry::{page_open_action, BlockSpec, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

/// Toy module used by acceptance tests: adding it only touches this file and the registry row.
pub struct DemoModule;

static META: ModuleMeta = ModuleMeta {
    key: "demo",
    title: "示例模块",
    theme: "demo",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

static BLOCKS: &[BlockSpec] = &[BlockSpec {
    key: "demo.sample",
    module_key: "demo",
    title: "示例内容",
    description: "注册表驱动的玩具区块",
    style: "shared_card",
}];

#[async_trait]
impl CapabilityModule for DemoModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn blocks(&self) -> &'static [BlockSpec] {
        BLOCKS
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![page_open_action(&META, "demo.page", "示例页面")]
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        let mut p = PageDoc::new("demo.page", "示例页面");
        p.scope_theme = Some("demo".into());
        p.allowed_variables = vec!["示例值".into()];
        p.blocks.push(BlockInstance {
            key: "demo_block".into(),
            block_key: "demo.sample".into(),
            data: serde_json::json!({"message": "来自示例模块"}),
            style: Default::default(),
            rule: None,
            enabled: true,
        });
        vec![p]
    }

    fn allowed_variables(&self, _page_key: &str) -> &'static [&'static str] {
        &["示例值"]
    }

    async fn render_page(
        &self,
        _cx: &ModuleContext,
        page_key: &str,
        _params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        if page_key != "demo.page" {
            return Err(ModuleError(format!("unknown demo page {page_key}")));
        }
        let mut plan = RenderPlan::simple("示例页面", "示例模块已通过注册表加载。");
        plan.page_key = Some("demo.page".into());
        Ok(plan)
    }
}
