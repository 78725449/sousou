use async_trait::async_trait;
use serde_json::{json, Value};
use sousou_core::*;

use crate::menu::registry::{page_open_action, page_plan, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

pub struct AssetsModule;

static META: ModuleMeta = ModuleMeta {
    key: "assets",
    title: "频道群组管理",
    theme: "assets",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

fn page(key: &str, title: &str, kind: &str) -> PageDoc {
    let mut p = PageDoc::new(key, title);
    p.scope_theme = Some("assets".into());
    p.blocks.push(BlockInstance {
        key: "assets_list".into(),
        block_key: "shared.task_list".into(),
        data: json!({"kind": kind}),
        style: Default::default(),
        rule: None,
        enabled: true,
    });
    p
}

#[async_trait]
impl CapabilityModule for AssetsModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![
            page_open_action(&META, "assets.group", "群组管理"),
            page_open_action(&META, "assets.channel", "频道管理"),
            crate::menu::registry::run_action(&META, "me.assets", "频道 / 群组资产", json!({})),
        ]
    }

    fn default_actions(&self) -> Vec<ActionRef> {
        vec![
            ActionRef::open_page("xassetsg", "assets", "assets.group"),
            ActionRef::open_page("xassetsc", "assets", "assets.channel"),
        ]
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        vec![
            page("assets.group", "群组管理", "group"),
            page("assets.channel", "频道管理", "channel"),
        ]
    }

    fn default_placements(&self) -> Vec<PlacementNode> {
        let mut g = PlacementNode::new("rassetsg", ROOT_PAGE_KEY, "群组管理");
        g.icon = "👥".into();
        g.slot = 3;
        g.order = 10;
        g.action_key = Some("xassetsg".into());
        let mut c = PlacementNode::new("rassetsc", ROOT_PAGE_KEY, "频道管理");
        c.icon = "📣".into();
        c.slot = 3;
        c.order = 20;
        c.action_key = Some("xassetsc".into());
        vec![g, c]
    }

    async fn render_page(
        &self,
        cx: &ModuleContext,
        page_key: &str,
        _params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        let p = match page_key {
            "assets.group" => crate::pages::render_me_assets(&cx.ctx, cx.uid, "group").await,
            "assets.channel" => crate::pages::render_me_assets(&cx.ctx, cx.uid, "channel").await,
            _ => return Err(ModuleError(format!("unknown assets page {page_key}"))),
        };
        Ok(page_plan(p))
    }
}
