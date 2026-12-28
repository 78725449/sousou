//! 搜索页点击归因链接：为本次搜索结果页的每条结果/广告签发 `TrafficToken`。
//!
//! 由 `TrafficLinkBuilder` 唯一签发（渲染层不自行拼 token，也不自行拼 `/r/{token}`）。
//! Bot 结果页、MiniApp 与后台编排搜索回调预览共用同一实现。

use std::collections::HashMap;

use crate::ads::AD_KIND_KEYWORD_RANK;
use crate::keyword::normalize_keyword;
use crate::models::{SearchRequest, SearchResponse};
use crate::traffic::{ActorContext, MintRequest, TrafficLinkBuilder, TrafficPurpose, TrafficRef};

/// 搜索页每条结果/广告的唯一跳转 URL（由 TrafficLinkBuilder 签发，渲染层不自行拼 token）。
#[derive(Debug, Default, Clone)]
pub struct SearchTrackedLinks {
    /// Bot 渲染用 URL（有 PUBLIC_BASE_URL 时为 `/r/{token}`，否则退回目标 URL）。
    pub ranked_ads: HashMap<i64, String>,
    pub campaigns: HashMap<i64, String>,
    /// MiniApp 使用的令牌映射（不依赖 PUBLIC_BASE_URL，走 `/api/traffic/open` 精确归因）。
    pub ranked_ad_tokens: HashMap<i64, String>,
    pub campaign_tokens: HashMap<i64, String>,
}

/// 为本次搜索结果页签发点击令牌；同一 search_task 下每条结果/广告各一枚，同任务重渲染可复用。
pub async fn build_search_tracked_links(
    resp: &SearchResponse,
    req: &SearchRequest,
    actor: &ActorContext,
    base_trace: &TrafficRef,
    builder: &TrafficLinkBuilder<'_>,
) -> SearchTrackedLinks {
    let mut out = SearchTrackedLinks::default();
    if !builder.is_live() {
        return out;
    }
    let query_norm = normalize_keyword(&req.raw_query);
    let origin = builder.public_origin();
    for ad in &resp.ranked_ads {
        let mut trace = base_trace.clone();
        trace.order_id = Some(ad.order_id);
        trace.campaign_id = None;
        let Ok(token) = builder
            .mint_token(&MintRequest {
                actor,
                trace: &trace,
                purpose: TrafficPurpose::AdClick,
                target_kind: "ad_order",
                target_ref: &ad.order_id.to_string(),
                target_url: &ad.target_url,
                entry_kind: actor.entry_kind,
                meta: serde_json::json!({
                    "placement": AD_KIND_KEYWORD_RANK,
                    "rank": ad.rank,
                    "query_norm": query_norm,
                    "keyword_norm": if ad.keyword_norm.is_empty() { query_norm.clone() } else { ad.keyword_norm.clone() },
                }),
            })
            .await
        else {
            continue;
        };
        out.ranked_ad_tokens.insert(ad.order_id, token.token.clone());
        out.ranked_ads.insert(
            ad.order_id,
            match &origin {
                Some(origin) => format!("{origin}/r/{}", token.token),
                None => ad.target_url.clone(),
            },
        );
    }
    for (placement, ad) in [
        ("search_top", resp.top_ad.as_ref()),
        ("button_sponsor", resp.button_sponsor.as_ref()),
    ] {
        let Some(ad) = ad else { continue };
        let mut trace = base_trace.clone();
        trace.campaign_id = Some(ad.campaign_id);
        let Ok(token) = builder
            .mint_token(&MintRequest {
                actor,
                trace: &trace,
                purpose: TrafficPurpose::AdClick,
                target_kind: "ad_campaign",
                target_ref: &ad.campaign_id.to_string(),
                target_url: &ad.target_url,
                entry_kind: actor.entry_kind,
                meta: serde_json::json!({
                    "placement": placement,
                    "query_norm": query_norm,
                }),
            })
            .await
        else {
            continue;
        };
        out.campaign_tokens.insert(ad.campaign_id, token.token.clone());
        out.campaigns.insert(
            ad.campaign_id,
            match &origin {
                Some(origin) => format!("{origin}/r/{}", token.token),
                None => ad.target_url.clone(),
            },
        );
    }
    out
}
