use async_trait::async_trait;
use serde_json::{json, Value};
use sousou_core::*;

use crate::menu::registry::{page_open_action, page_plan, BlockSpec, CapabilityModule, ModuleContext, ModuleError, ModuleMeta, ModuleStatus};

pub struct AdsModule;

static META: ModuleMeta = ModuleMeta {
    key: "ads",
    title: "营销与广告",
    theme: "ads",
    status: ModuleStatus::Ready,
    surfaces: &["bot", "admin_preview"],
    requires: &[],
    version: 1,
};

static BLOCKS: &[BlockSpec] = &[
    BlockSpec { key: "ads.catalog", module_key: "ads", title: "广告类型目录", description: "可投放的广告类型", style: "link_grid" },
    BlockSpec { key: "ads.orders", module_key: "ads", title: "订单摘要", description: "广告订单与余额", style: "stat_row" },
];

const KINDS: &[(&str, &str, &str)] = &[
    ("ads.keyword_rank", "关键词排名广告", "keyword_rank"),
    ("ads.brand_cert", "品牌认证广告", "brand_cert"),
    ("ads.search_top_carousel", "搜索结果顶部轮播广告", "search_top_carousel"),
    ("ads.search_bottom_button", "搜索结果底部按钮", "search_bottom_button"),
    ("ads.group_pinned_carousel", "群组置顶轮播广告", "group_pinned_carousel"),
    ("ads.channel_ad", "频道广告", "channel_ad"),
];

fn page(key: &str, title: &str) -> PageDoc {
    let mut p = PageDoc::new(key, title);
    p.scope_theme = Some("ads".into());
    p
}

#[async_trait]
impl CapabilityModule for AdsModule {
    fn meta(&self) -> &'static ModuleMeta {
        &META
    }

    fn blocks(&self) -> &'static [BlockSpec] {
        BLOCKS
    }

    fn actions(&self) -> Vec<ActionSpec> {
        let mut out = vec![
            page_open_action(&META, "ads.center", "营销中心"),
            page_open_action(&META, "ads.keyword_home", "关键词广告首页"),
            page_open_action(&META, "ads.hot", "关键词广告 · 热门"),
            page_open_action(&META, "ads.expiring", "关键词广告 · 即将到期"),
        ];
        for (key, title, _) in KINDS {
            out.push(page_open_action(&META, key, title));
        }
        out.push(crate::menu::registry::run_action(&META, "ads.coupon", "营销优惠码", json!({})));
        out.push(crate::menu::registry::run_action(&META, "ads.center:keyword_rank", "广告类型 · 关键词排名", json!({"args":"keyword_rank"})));
        out
    }

    fn default_pages(&self) -> Vec<PageDoc> {
        let mut out = vec![
            page("ads.center", "营销中心"),
            page("ads.keyword_home", "关键词广告首页"),
            page("ads.hot", "关键词广告 · 热门"),
            page("ads.expiring", "关键词广告 · 即将到期"),
        ];
        for (key, title, _) in KINDS {
            out.push(page(key, title));
        }
        out
    }

    async fn render_page(
        &self,
        cx: &ModuleContext,
        page_key: &str,
        _params: &Value,
    ) -> std::result::Result<RenderPlan, ModuleError> {
        let p = match page_key {
            "ads.center" => crate::pages::render_ads_center(&cx.ctx, cx.uid, "").await,
            "ads.keyword_home" => crate::pages::render_keyword_ad_home(&cx.ctx).await,
            "ads.hot" => crate::pages::render_keyword_rank_hot(&cx.ctx).await,
            "ads.expiring" => crate::pages::render_keyword_rank_expiring(&cx.ctx).await,
            other => {
                let kind = KINDS
                    .iter()
                    .find(|(key, _, _)| *key == other)
                    .map(|(_, _, kind)| *kind)
                    .ok_or_else(|| ModuleError(format!("unknown ads page {other}")))?;
                crate::pages::render_ads_center(&cx.ctx, cx.uid, kind).await
            }
        };
        Ok(page_plan(p))
    }
}
