use async_trait::async_trait;
use serde_json::{json, Value};
use sousou_core::*;

use crate::menu::registry::{page_open_action, page_plan, BlockSpec, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

pub struct DiscoverModule;

static META: ModuleMeta = ModuleMeta {
    key: "discover",
    title: "发现",
    theme: "discover",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

static BLOCKS: &[BlockSpec] = &[
    BlockSpec { key: "discover.recommendations", module_key: "discover", title: "推荐位", description: "按用户画像生成的发现推荐", style: "shared_card" },
    BlockSpec { key: "discover.category_grid", module_key: "discover", title: "分类入口", description: "分类按钮网格", style: "link_grid" },
];

fn page(key: &str, title: &str, vars: &[&str]) -> PageDoc {
    let mut p = PageDoc::new(key, title);
    p.scope_theme = Some("discover".into());
    p.allowed_variables = vars.iter().map(|v| (*v).to_string()).collect();
    p
}

#[async_trait]
impl CapabilityModule for DiscoverModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn blocks(&self) -> &'static [BlockSpec] {
        BLOCKS
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![
            page_open_action(&META, "discover", "发现页"),
            page_open_action(&META, "discover.keywords", "发现 · 分类关键词"),
            crate::menu::registry::run_action(&META, "search.keyword", "搜索关键词", json!({})),
        ]
    }

    fn default_actions(&self) -> Vec<ActionRef> {
        vec![ActionRef::open_page("xdiscover", "discover", "discover")]
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        vec![
            page("discover", "发现", &["推荐位", "分类提示"]),
            page("discover.keywords", "发现 · 分类关键词", &["推荐位", "分类提示"]),
        ]
    }

    fn default_placements(&self) -> Vec<PlacementNode> {
        let mut n = PlacementNode::new("rdiscover", ROOT_PAGE_KEY, "发现");
        n.icon = "🧭".into();
        n.slot = 0;
        n.order = 20;
        n.action_key = Some("xdiscover".into());
        vec![n]
    }

    async fn render_page(
        &self,
        cx: &ModuleContext,
        page_key: &str,
        params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        let page = match page_key {
            "discover" => crate::pages::render_discover_categories(&cx.ctx, cx.uid, 0).await,
            "discover.keywords" => {
                let idx = params
                    .get("category")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as usize);
                crate::pages::render_discover_keywords(&cx.ctx, cx.uid, idx).await
            }
            _ => return Err(ModuleError(format!("unknown discover page {page_key}"))),
        };
        Ok(page_plan(page))
    }

    async fn handle_action(
        &self,
        _cx: &ModuleContext,
        _action: &ActionRef,
        _args: &ActionArgs,
    ) -> std::result::Result<ActionOutcome, ModuleError> {
        Err(ModuleError("discover actions are opened by router".into()))
    }
}
