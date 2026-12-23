use async_trait::async_trait;
use serde_json::Value;
use sousou_core::*;

use crate::menu::registry::{page_open_action, page_plan, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

pub struct RankingModule;

static META: ModuleMeta = ModuleMeta {
    key: "ranking",
    title: "榜单",
    theme: "ranking",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

fn page(key: &str, title: &str) -> PageDoc {
    let mut p = PageDoc::new(key, title);
    p.scope_theme = Some("ranking".into());
    p
}

#[async_trait]
impl CapabilityModule for RankingModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![
            page_open_action(&META, "ranking.overview", "榜单总览"),
            page_open_action(&META, "ranking.newcomer", "新秀榜"),
            page_open_action(&META, "ranking.group", "群组榜"),
            page_open_action(&META, "ranking.channel", "频道榜"),
            page_open_action(&META, "ranking.video", "内容榜"),
        ]
    }

    fn default_actions(&self) -> Vec<ActionRef> {
        vec![ActionRef::open_page("xrank", "ranking", "ranking.overview")]
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        vec![
            page("ranking.overview", "榜单总览"),
            page("ranking.newcomer", "新秀榜"),
            page("ranking.group", "群组榜"),
            page("ranking.channel", "频道榜"),
            page("ranking.video", "内容榜"),
        ]
    }

    fn default_placements(&self) -> Vec<PlacementNode> {
        let mut n = PlacementNode::new("rrank", ROOT_PAGE_KEY, "群频道榜");
        n.icon = "🏆".into();
        n.slot = 1;
        n.order = 10;
        n.action_key = Some("xrank".into());
        vec![n]
    }

    async fn render_page(
        &self,
        cx: &ModuleContext,
        page_key: &str,
        _params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        let page = match page_key {
            "ranking.overview" => crate::pages::render_rank_overview(&cx.ctx).await,
            "ranking.newcomer" => crate::pages::render_rank_board(&cx.ctx, "newcomer").await,
            "ranking.group" => crate::pages::render_rank_board(&cx.ctx, "group").await,
            "ranking.channel" => crate::pages::render_rank_board(&cx.ctx, "channel").await,
            "ranking.video" => crate::pages::render_rank_board(&cx.ctx, "video").await,
            _ => return Err(ModuleError(format!("unknown ranking page {page_key}"))),
        };
        Ok(page_plan(page))
    }

    async fn handle_action(
        &self,
        _cx: &ModuleContext,
        _action: &ActionRef,
        _args: &ActionArgs,
    ) -> std::result::Result<ActionOutcome, ModuleError> {
        Err(ModuleError("ranking actions are opened by router".into()))
    }
}
