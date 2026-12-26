//! 发现页与数据源采集后台模块：候选池、来源配置、触发采集、发现页分类与反馈指标。
//! 从 console.rs 按业务纵切，路由仍由 console::console_routes 统一挂载。

use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Query, State},
    http::HeaderMap,
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use sousou_core::{
    CrawlSource, DiscoveryLink, HotWindow, TRAFFIC_EVENT_BOT_START, TRAFFIC_EVENT_CLICK,
    TRAFFIC_EVENT_CONTENT_OPEN, TRAFFIC_EVENT_IMPRESSION, TRAFFIC_EVENT_NOT_INTERESTED,
};
use crate::AdminState;

// ----------------------------------------------------------------------------
// Discovery links (P3): link-only candidates; harvesting is a separate switch
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct DiscoveryLinksQuery {
    state: Option<String>,
    limit: Option<usize>,
}

pub(super) async fn list_discovery_links_admin(
    State(st): State<AdminState>,
    Query(q): Query<DiscoveryLinksQuery>,
) -> ApiResult {
    let state = q.state.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let limit = q.limit.unwrap_or(100).min(500);
    let links = st.engine.storage.list_discovery_links(state, limit).await?;
    Ok(Json(json!({ "links": links })))
}

#[derive(Deserialize)]
pub(super) struct DiscoveryLinkReq {
    keyword: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    provider: String,
    username: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    member_count: i32,
    #[serde(default)]
    kind: String,
}

#[derive(Deserialize)]
pub(super) struct DiscoveryLinksReq {
    links: Vec<DiscoveryLinkReq>,
}

pub(super) async fn record_discovery_links_admin(
    State(st): State<AdminState>,
    Json(body): Json<DiscoveryLinksReq>,
) -> ApiResult {
    let mut links = Vec::new();
    for l in body.links {
        let username = l.username.trim().trim_start_matches('@').to_string();
        let keyword = l.keyword.trim().to_string();
        if username.is_empty() || keyword.is_empty() {
            continue;
        }
        links.push(DiscoveryLink {
            id: 0,
            keyword,
            source: CrawlSource::from_code(if l.source.trim().is_empty() {
                "manual"
            } else {
                l.source.trim()
            }),
            provider: l.provider.trim().to_string(),
            username,
            title: l.title,
            member_count: l.member_count,
            kind: if l.kind.trim().is_empty() {
                "channel".to_string()
            } else {
                l.kind.trim().to_string()
            },
            harvest_state: "pending".to_string(),
            discovered_at: None,
        });
    }
    let harvest = sousou_crawler::discovery_queue::harvest_enabled();
    let (recorded, queued) = sousou_crawler::discovery_queue::record_and_maybe_harvest(
        st.engine.storage.as_ref(),
        &links,
        50,
        harvest,
    )
    .await?;
    audit(
        &st,
        "discovery.links.record",
        "discovery_links",
        json!({ "recorded": recorded, "queued": queued, "harvest_enabled": harvest }),
    )
    .await;
    Ok(Json(json!({ "recorded": recorded, "queued": queued, "harvest_enabled": harvest })))
}

fn discovery_sources_payload(st: &AdminState, config: &sousou_crawler::DiscoverySourcesConfig) -> Value {
    let available: Vec<Value> = st
        .crawler
        .sources
        .kinds()
        .into_iter()
        .map(|kind| {
            let keyword_driven = st
                .crawler
                .sources
                .get(&kind)
                .map(|a| a.keyword_driven())
                .unwrap_or(false);
            json!({
                "kind": kind.code(),
                "label": kind.label(),
                "keyword_driven": keyword_driven,
            })
        })
        .collect();
    json!({ "config": config, "available": available })
}

pub(super) async fn admin_get_discovery_sources(State(st): State<AdminState>) -> ApiResult {
    let config = st.crawler.discovery_sources_config().await;
    Ok(Json(discovery_sources_payload(&st, &config)))
}

pub(super) async fn admin_set_discovery_sources(
    State(st): State<AdminState>,
    Json(config): Json<sousou_crawler::DiscoverySourcesConfig>,
) -> ApiResult {
    sousou_crawler::discovery_sources::validate_config(&st.crawler.sources, &config)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    st.crawler
        .save_discovery_sources_config(&config)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    audit(
        &st,
        "discovery.sources.update",
        "discovery_sources",
        json!({
            "enabled": config.enabled,
            "interval_secs": config.interval_secs,
            "sources": config.sources.len(),
        }),
    )
    .await;
    Ok(Json(discovery_sources_payload(&st, &config)))
}

#[derive(Deserialize)]
pub struct RunDiscoveryReq {
    #[serde(default)]
    keyword: Option<String>,
}

pub(super) async fn admin_run_discovery(
    State(st): State<AdminState>,
    Json(body): Json<RunDiscoveryReq>,
) -> ApiResult {
    let keyword = body
        .keyword
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty());
    let summary = st
        .crawler
        .run_discovery_now(keyword)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    audit(
        &st,
        "discovery.run",
        "discovery_sources",
        json!({ "keyword": keyword, "summary": summary }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "summary": summary })))
}

pub(super) async fn harvest_discovery_links_admin(State(st): State<AdminState>) -> ApiResult {
    if !sousou_crawler::discovery_queue::harvest_enabled() {
        return Err(ApiError::bad_request(
            "DISCOVERY_HARVEST_ENABLED is off: discovery only records links",
        ));
    }
    let (recorded, queued) = sousou_crawler::discovery_queue::record_and_maybe_harvest(
        st.engine.storage.as_ref(),
        &[],
        50,
        true,
    )
    .await?;
    audit(&st, "discovery.harvest", "discovery_links", json!({ "queued": queued })).await;
    Ok(Json(json!({ "recorded": recorded, "queued": queued })))
}


// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct DiscoverCategoriesQuery {
    pub window: Option<String>,
    pub limit: Option<usize>,
}

/// 发现页分类 = 已启用分类 + 实际命中该分类内容的搜索关键词（按时间窗搜索次数降序）。
pub async fn public_discover_categories(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Query(q): Query<DiscoverCategoriesQuery>,
) -> ApiResult {
    let window = q
        .window
        .as_deref()
        .and_then(HotWindow::from_code)
        .unwrap_or(HotWindow::DEFAULT);
    let per_category = q.limit.unwrap_or(8).clamp(1, 12);
    let data = sousou_core::queries::discover_categories(st.engine.storage.as_ref(), window, per_category).await;
    let degradation = data.degradation.clone();
    let total = data.total;
    let session = crate::webapp_session(&headers, &st).await;
    let profile: Option<sousou_core::DiscoveryUserProfile> = match &session {
        Some(s) => Some(sousou_core::load_user_behavior_profile(st.engine.storage.as_ref(), s.uid, 30, 14.0).await.into()),
        None => None,
    };
    let surface = sousou_core::ProductSurface::MiniAppCategoryKeyword;
    let config = sousou_core::ProductPipelineConfig::category_keyword(surface);
    let mut ranked_input = 0usize;
    let mut ranked_output = 0usize;
    let categories_json: Vec<serde_json::Value> = data
        .categories
        .into_iter()
        .map(|c| {
            let keywords_json: Vec<serde_json::Value> = match &profile {
                Some(p) => {
                    let input_len = c.keywords.len();
                    let (ranked, _) =
                        sousou_core::personalize_category_keywords(&c.keywords, p, &config);
                    ranked_input += input_len;
                    ranked_output += ranked.len();
                    ranked
                        .into_iter()
                        .map(|(k, n, score)| json!({ "keyword": k, "count": n, "personalized": true, "score": score }))
                        .collect()
                }
                None => c
                    .keywords
                    .into_iter()
                    .map(|(k, n)| json!({ "keyword": k, "count": n }))
                    .collect(),
            };
            json!({
                "emoji": c.emoji,
                "name": c.name,
                "total": c.total,
                "keywords": keywords_json,
            })
        })
        .collect();
    let new_hot: Vec<serde_json::Value> = data
        .unmatched
        .into_iter()
        .take(per_category)
        .map(|(k, n)| json!({ "keyword": k, "count": n }))
        .collect();
    let pipeline = sousou_core::ProductPipelineReport::new(surface, degradation.clone()).with_stage(
        "rank_keywords",
        ranked_input,
        ranked_output,
        0,
    );
    Ok(Json(json!({
        "window": window.code(),
        "label": window.label(),
        "total": total,
        "personalized": session.is_some(),
        "surface": surface.as_str(),
        "degraded": degradation.degraded,
        "reason": degradation.reason,
        "pipeline": pipeline,
        "categories": categories_json,
        "new_hot": new_hot,
    })))
}

/// 发现页反馈闭环指标：近 N 天曝光 / 点击 / 不感兴趣 计数 + 不感兴趣 Top 主体（来自统一 traffic_events）。
pub(super) async fn admin_discovery_metrics(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let days = q
        .get("days")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(7)
        .clamp(1, 90);
    let since = Utc::now() - chrono::Duration::days(days);
    let events = st
        .engine
        .storage
        .list_traffic_events_since(since, 100_000)
        .await
        .unwrap_or_default();
    let surfaces = [
        "bot_discovery",
        "bot_discovery_feedback",
        "miniapp_category",
        "miniapp_discovery",
    ];
    let mut impressions = 0i64;
    let mut clicks = 0i64;
    let mut not_interested = 0i64;
    let mut negative_by_peer: HashMap<String, i64> = HashMap::new();
    for event in &events {
        // 发现页推荐深链点击：/start 命中 search_intent 令牌时写 bot_start + placement=discovery_top。
        if event.event_type == TRAFFIC_EVENT_BOT_START && event.placement == "discovery_top" {
            clicks += 1;
            continue;
        }
        if !surfaces.iter().any(|s| event.surface.starts_with(s)) {
            continue;
        }
        match event.event_type.as_str() {
            TRAFFIC_EVENT_IMPRESSION => impressions += 1,
            // 发现页只把自己的显式 click / content_open 计为点击；miniapp_like / inline_chosen 独立语义不混入。
            TRAFFIC_EVENT_CLICK | TRAFFIC_EVENT_CONTENT_OPEN => clicks += 1,
            TRAFFIC_EVENT_NOT_INTERESTED => {
                not_interested += 1;
                if event.target_kind == "peer" {
                    *negative_by_peer.entry(event.target_ref.clone()).or_insert(0) += 1;
                }
            }
            _ => {}
        }
    }
    let mut top_negative: Vec<(String, i64)> = negative_by_peer.into_iter().collect();
    top_negative.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top_negative.truncate(10);
    Ok(Json(json!({
        "days": days,
        "impressions": impressions,
        "clicks": clicks,
        "not_interested": not_interested,
        "top_not_interested": top_negative,
        "runtime": sousou_core::discovery_runtime_metrics(),
    })))
}
