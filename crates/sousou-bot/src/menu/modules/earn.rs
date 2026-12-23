use async_trait::async_trait;
use serde_json::{json, Value};
use sousou_core::*;

use crate::menu::registry::{page_open_action, page_plan, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

pub struct EarnModule;

static META: ModuleMeta = ModuleMeta {
    key: "earn",
    title: "赚钱",
    theme: "earn",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

fn page(key: &str, title: &str) -> PageDoc {
    let mut p = PageDoc::new(key, title);
    p.scope_theme = Some("earn".into());
    p
}

#[async_trait]
impl CapabilityModule for EarnModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![
            page_open_action(&META, "earn.home", "赚钱 · 首页"),
            page_open_action(&META, "earn.share", "一键分享"),
            page_open_action(&META, "earn.invite", "邀请好友"),
            page_open_action(&META, "earn.badge", "昵称奖励"),
            page_open_action(&META, "earn.bio", "个人简介奖励"),
            page_open_action(&META, "earn.follow", "关注官方频道"),
            crate::menu::registry::run_action(&META, "invite.tiers", "佣金账单 / 下级列表", json!({})),
            crate::menu::registry::run_action(&META, "invite.leaderboard", "邀请排行榜", json!({})),
            crate::menu::registry::run_action(&META, "invite.bonus", "红利计划", json!({})),
            crate::menu::registry::run_action(&META, "wallet.withdraw", "申请提现", json!({})),
            crate::menu::registry::run_action(&META, "growth.boost", "付费放大", json!({})),
            crate::menu::registry::run_action(&META, "growth.botgram", "Botgram 变现", json!({})),
        ]
    }

    fn default_actions(&self) -> Vec<ActionRef> {
        vec![ActionRef::open_page("xearn", "earn", "earn.home")]
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        [
            ("earn.home", "赚钱 · 首页"),
            ("earn.share", "一键分享"),
            ("earn.invite", "邀请好友"),
            ("earn.badge", "昵称奖励"),
            ("earn.bio", "个人简介奖励"),
            ("earn.follow", "关注官方频道"),
        ]
        .into_iter()
        .map(|(k, t)| page(k, t))
        .collect()
    }

    fn default_placements(&self) -> Vec<PlacementNode> {
        let mut n = PlacementNode::new("rearn", ROOT_PAGE_KEY, "赚钱");
        n.icon = "🎁".into();
        n.slot = 2;
        n.order = 20;
        n.action_key = Some("xearn".into());
        vec![n]
    }

    async fn render_page(
        &self,
        cx: &ModuleContext,
        page_key: &str,
        _params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        let p = match page_key {
            "earn.home" => crate::pages::render_earn_home(&cx.ctx, cx.uid).await,
            "earn.share" => crate::pages::render_earn_share(&cx.ctx, cx.uid, "a:nav.start").await,
            "earn.invite" => crate::pages::render_me_invite(&cx.ctx, cx.uid, "a:nav.start").await,
            "earn.badge" => crate::pages::render_earn_badge(&cx.ctx),
            "earn.bio" => crate::pages::render_earn_bio(&cx.ctx),
            "earn.follow" => crate::pages::render_earn_follow(&cx.ctx, cx.uid).await,
            _ => return Err(ModuleError(format!("unknown earn page {page_key}"))),
        };
        Ok(page_plan(p))
    }
}
