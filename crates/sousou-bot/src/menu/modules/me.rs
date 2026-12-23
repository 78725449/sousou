use async_trait::async_trait;
use serde_json::{json, Value};
use sousou_core::*;

use crate::menu::registry::{page_open_action, page_plan, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

pub struct MeModule;

static META: ModuleMeta = ModuleMeta {
    key: "me",
    title: "我的",
    theme: "me",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

fn page(key: &str, title: &str) -> PageDoc {
    let mut p = PageDoc::new(key, title);
    p.scope_theme = Some("me".into());
    p
}

#[async_trait]
impl CapabilityModule for MeModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![
            page_open_action(&META, "me.overview", "我的 · 首页"),
            page_open_action(&META, "me.marketing", "营销中心"),
            page_open_action(&META, "me.bills", "历史账单"),
            page_open_action(&META, "me.recharge", "充值方式"),
            page_open_action(&META, "me.usdt", "USDT 充值"),
            page_open_action(&META, "me.invite", "邀请好友"),
            page_open_action(&META, "me.growth", "增长台"),
            page_open_action(&META, "me.report", "增长报表"),
            page_open_action(&META, "me.recall", "召回提醒"),
            page_open_action(&META, "me.wallet", "申请提现"),
            crate::menu::registry::run_action(&META, "me.recharge.okpay", "Okpay 付款", json!({})),
            crate::menu::registry::run_action(&META, "wallet.withdraw", "申请提现", json!({})),
        ]
    }

    fn default_actions(&self) -> Vec<ActionRef> {
        vec![ActionRef::open_page("xme", "me", "me.overview")]
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        [
            ("me.overview", "我的 · 首页"),
            ("me.marketing", "营销中心"),
            ("me.bills", "历史账单"),
            ("me.recharge", "充值方式"),
            ("me.usdt", "USDT 充值"),
            ("me.invite", "邀请好友"),
            ("me.growth", "增长台"),
            ("me.report", "增长报表"),
            ("me.recall", "召回提醒"),
            ("me.wallet", "申请提现"),
        ]
        .into_iter()
        .map(|(k, t)| page(k, t))
        .collect()
    }

    fn default_placements(&self) -> Vec<PlacementNode> {
        let mut n = PlacementNode::new("rme", ROOT_PAGE_KEY, "我的");
        n.icon = "👤".into();
        n.slot = 1;
        n.order = 20;
        n.action_key = Some("xme".into());
        vec![n]
    }

    async fn render_page(
        &self,
        cx: &ModuleContext,
        page_key: &str,
        _params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        let p = match page_key {
            "me.overview" => crate::pages::render_me_overview(&cx.ctx, cx.uid, &cx.display_name).await,
            "me.marketing" => crate::pages::render_me_marketing(&cx.ctx, cx.uid).await,
            "me.bills" => crate::pages::render_me_bills(&cx.ctx, cx.uid).await,
            "me.recharge" => crate::pages::render_me_recharge("a:nav.start"),
            "me.usdt" => crate::pages::render_me_usdt(&cx.ctx),
            "me.invite" => crate::pages::render_me_invite(&cx.ctx, cx.uid, "a:nav.start").await,
            "me.growth" => crate::pages::render_me_growth(&cx.ctx, cx.uid).await,
            "me.report" => crate::pages::render_me_report(&cx.ctx, cx.uid).await,
            "me.recall" => crate::pages::render_me_recall(&cx.ctx, cx.uid).await,
            "me.wallet" => crate::pages::render_wallet_withdraw(&cx.ctx, cx.uid).await,
            _ => return Err(ModuleError(format!("unknown me page {page_key}"))),
        };
        Ok(page_plan(p))
    }
}
