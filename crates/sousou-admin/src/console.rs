//! Admin console API (`/api/admin/*`): ad review, wallet ledger, withdrawals,
//! moderation (reports, takedown, peers, blacklist), analytics and audit trail.
//! Every route here sits behind [`require_admin`].

use crate::AdminState;
use chrono::Utc;
use axum::{
    extract::{Path, Query, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use sousou_core::*;
use tracing::info;

mod discovery;
mod rankings;
mod bots;
mod agents;
mod menu;
mod moderation;
mod hot;
mod platform;
mod webapp;
mod collection;
mod keywords;
mod annotations;
mod peers;
mod admission;
mod ads;
mod finance;
mod users;
use users::{
    admin_get_notify_templates, admin_list_users, admin_set_notify_templates, admin_set_user_ban,
};
use finance::{
    adjust_wallet, list_transactions, list_wallets, list_withdrawals, mark_withdrawal_paid,
    reject_withdrawal, wallet_detail,
};
use ads::{
    admin_ad_options, admin_ad_order_issue, admin_delete_ad_slot, admin_deliver_ad_order,
    admin_get_payment_channels, admin_list_ad_orders, admin_list_ad_slots, admin_refund_ad_order,
    admin_review_ad_order, admin_set_payment_channels, admin_upsert_ad_slot, ListParams,
};
pub use admission::{apply_group_indexing, ApplyIndexingReq};
use peers::{
    admin_claim_peer, admin_list_peers, admin_quick_peer, admin_update_peer_settings,
    group_settings_for_peer, submission_capabilities,
};
use admission::{admin_list_admission_reviews, admin_review_admission};
use keywords::{
    import_seeds, list_keywords, remove_blacklist_rule, reset_keywords, start_rereview,
    start_vector_rebuild, test_keywords, update_keywords,
};
use annotations::{
    admin_list_annotations, admin_reannotate_annotations, admin_upsert_annotation,
};
pub use collection::{admin_collection_items, CollectionItemsQuery};
use collection::doc_kinds_for_collection;
pub use webapp::{
    set_group_security_policy, toggle_group_growth, webapp_behavior, webapp_get_preferences,
    webapp_growth, webapp_me, webapp_put_preferences, GroupGrowthToggleReq,
    GroupSecurityPolicyReq, WebappPreferenceReq,
};
use webapp::{admin_list_search_tasks, admin_search_task_events};
pub use hot::{public_hot_keywords, HotKeywordsQuery};
use hot::{
    admin_delete_hot_category, admin_list_hot_categories, admin_list_hot_keywords,
    admin_reorder_hot_categories, admin_reorder_hot_keywords, admin_upsert_hot_category,
    admin_upsert_hot_keyword,
};
use platform::{
    admin_bot_simulate, admin_get_brand, admin_list_capabilities, admin_orchestration_schema,
    admin_set_brand,
};
pub use moderation::{parse_takedown_target, TakedownTarget};
use moderation::{list_peers, list_reports, resolve_report, review_peer, takedown};
pub use agents::{
    agent_claim_task, agent_complete_task, agent_heartbeat, AgentClaimReq, AgentCompleteReq,
    AgentHeartbeatReq,
};
use agents::list_collector_nodes_admin;
use menu::{
    delete_menu_item_admin, get_menu_root_admin, list_menu_items_admin, preview_menu_admin,
    set_menu_root_admin, upsert_menu_item_admin,
};
pub use bots::{
    webapp_delete_bot, webapp_list_bots, webapp_rename_bot, webapp_set_bot_active,
    BotActiveReq, BotNameReq,
};
use bots::{
    admin_bind_bot_instance, admin_bot_instance_growth, admin_delete_bot_instance,
    admin_get_bot_profile, admin_list_bot_instances, admin_list_cloned_bots,
    admin_rename_bot_instance, admin_set_bot_instance_active, admin_set_bot_profile,
    admin_sync_bot_instance_profile,
};
pub use rankings::{expire_newcomer_tiers, recompute_rankings, RankingRecomputeSummary};
use rankings::{
    admin_delete_ranking_entry, admin_get_algorithm_weights, admin_list_ranking_entries,
    admin_reorder_ranking_entries, admin_set_algorithm_weights, admin_upsert_ranking_entry,
    list_rankings_admin, recompute_rankings_admin, upsert_ranking_def_admin,
};
use discovery::{
    admin_discovery_metrics, admin_get_discovery_sources, admin_run_discovery,
    admin_set_discovery_sources, harvest_discovery_links_admin, list_discovery_links_admin,
    record_discovery_links_admin,
};
pub use discovery::{public_discover_categories, DiscoverCategoriesQuery, RunDiscoveryReq};

/// Upper bound for a single manual wallet adjustment ($100k), a guard against typos.
const MAX_ADJUST_CENTS: i64 = 10_000_000;

pub fn console_routes(state: AdminState) -> Router<AdminState> {
    Router::new()
        .route("/api/admin/overview", get(overview))
        .route("/api/admin/ad-options", get(admin_ad_options))
        .route("/api/admin/ad-slots", get(admin_list_ad_slots).post(admin_upsert_ad_slot))
        .route("/api/admin/ad-slots/{id}", delete(admin_delete_ad_slot))
        .route("/api/admin/ad-orders", get(admin_list_ad_orders))
        .route("/api/admin/ad-orders/{id}/review", post(admin_review_ad_order))
        .route("/api/admin/ad-orders/{id}/deliver", post(admin_deliver_ad_order))
        .route("/api/admin/ad-orders/{id}/issue", post(admin_ad_order_issue))
        .route("/api/admin/ad-orders/{id}/refund", post(admin_refund_ad_order))
        .route("/api/admin/payment-channels", get(admin_get_payment_channels).post(admin_set_payment_channels))
        .route("/api/admin/earning-rules", get(admin_get_earning_rules).post(admin_set_earning_rules))
        .route("/api/admin/earnings/settle", post(admin_settle_earnings))
        .route("/api/admin/users", get(admin_list_users))
        .route("/api/admin/users/{uid}/ban", post(admin_set_user_ban))
        .route("/api/admin/wallets", get(list_wallets))
        .route("/api/admin/wallets/{uid}", get(wallet_detail))
        .route("/api/admin/wallets/{uid}/adjust", post(adjust_wallet))
        .route("/api/admin/transactions", get(list_transactions))
        .route("/api/admin/withdrawals", get(list_withdrawals))
        .route("/api/admin/withdrawals/{id}/paid", post(mark_withdrawal_paid))
        .route("/api/admin/withdrawals/{id}/reject", post(reject_withdrawal))
        .route("/api/admin/reports", get(list_reports))
        .route("/api/admin/reports/{id}/resolve", post(resolve_report))
        .route("/api/admin/takedown", post(takedown))
        .route("/api/admin/peers", get(list_peers))
        .route("/api/admin/peers/{id}/review", post(review_peer))
        .route("/api/admin/curation/rereview", post(start_rereview))
        .route("/api/admin/vectors/rebuild", post(start_vector_rebuild))
        .route("/api/admin/seeds", post(import_seeds))
        .route("/api/admin/keywords", get(list_keywords))
        .route("/api/admin/keywords/test", post(test_keywords))
        .route("/api/admin/keywords/{id}", axum::routing::put(update_keywords))
        .route("/api/admin/keywords/{id}/reset", post(reset_keywords))
        .route("/api/admin/blacklist/{id}", delete(remove_blacklist_rule))
        .route("/api/admin/analytics", get(analytics))
        .route("/api/admin/audit", get(audit_log))
        .route("/api/admin/dimensions", get(list_dimensions))
        .route("/api/admin/categories", post(upsert_category))
        .route("/api/admin/facets", post(upsert_facet))
        .route("/api/admin/quick-filters", post(upsert_quick_filter))
        .route("/api/admin/target-keywords", get(list_target_keywords).post(upsert_target_keyword))
        .route("/api/admin/keyword-targets", get(list_keyword_targets_admin).post(upsert_keyword_target_admin))
        .route("/api/admin/keyword-targets/{id}", delete(delete_keyword_target_admin))
        .route("/api/admin/discovery/links", get(list_discovery_links_admin).post(record_discovery_links_admin))
        .route("/api/admin/discovery/sources", get(admin_get_discovery_sources).post(admin_set_discovery_sources))
        .route("/api/admin/discovery/run", post(admin_run_discovery))
        .route("/api/admin/discovery/harvest", post(harvest_discovery_links_admin))
        .route("/api/admin/collector/nodes", get(list_collector_nodes_admin))
        .route("/api/admin/menu-items", get(list_menu_items_admin).post(upsert_menu_item_admin))
        .route("/api/admin/menu-root", get(get_menu_root_admin).post(set_menu_root_admin))
        .route("/api/admin/menu-preview", get(preview_menu_admin))
        .route("/api/admin/brand", get(admin_get_brand).post(admin_set_brand))
        .route("/api/admin/notify-templates", get(admin_get_notify_templates).post(admin_set_notify_templates))
        .route("/api/admin/bot-profile", get(admin_get_bot_profile).post(admin_set_bot_profile))
        .route(
            "/api/admin/bot-instances",
            get(admin_list_bot_instances).post(admin_bind_bot_instance),
        )
        .route("/api/admin/bot-instances/{username}", delete(admin_delete_bot_instance))
        .route("/api/admin/bot-instances/{username}/name", post(admin_rename_bot_instance))
        .route("/api/admin/bot-instances/{username}/active", post(admin_set_bot_instance_active))
        .route("/api/admin/bot-instances/{username}/sync-profile", post(admin_sync_bot_instance_profile))
        .route(
            "/api/admin/bot-instances/{username}/growth",
            get(admin_bot_instance_growth),
        )
        .route("/api/admin/cloned-bots", get(admin_list_cloned_bots))
        .route("/api/admin/discovery/metrics", get(admin_discovery_metrics))
        .route("/api/admin/capabilities", get(admin_list_capabilities))
        .route("/api/admin/orchestration-schema", get(admin_orchestration_schema))
        .route("/api/admin/bot-simulate", post(admin_bot_simulate))
        .route("/api/admin/menu-items/{id}", delete(delete_menu_item_admin))
        .route("/api/admin/rankings", get(list_rankings_admin).post(upsert_ranking_def_admin))
        .route("/api/admin/rankings/recompute", post(recompute_rankings_admin))
        .route("/api/admin/ranking-entries", get(admin_list_ranking_entries).post(admin_upsert_ranking_entry))
        .route("/api/admin/ranking-entries/reorder", post(admin_reorder_ranking_entries))
        .route("/api/admin/ranking-entries/{id}", delete(admin_delete_ranking_entry))
        .route("/api/admin/hot-categories", get(admin_list_hot_categories).post(admin_upsert_hot_category))
        .route("/api/admin/hot-categories/reorder", post(admin_reorder_hot_categories))
        .route("/api/admin/hot-categories/{slug}", delete(admin_delete_hot_category))
        .route("/api/admin/hot-keywords", get(admin_list_hot_keywords).post(admin_upsert_hot_keyword))
        .route("/api/admin/hot-keywords/reorder", post(admin_reorder_hot_keywords))
        .route("/api/admin/collection-items", get(admin_collection_items))
        .route("/api/admin/peers/manage", get(admin_list_peers))
        .route("/api/admin/peers/{id}/settings", post(admin_update_peer_settings))
        .route("/api/admin/peers/{id}/claim", post(admin_claim_peer))
        .route("/api/admin/peers/{id}/quick", post(admin_quick_peer))
        .route("/api/admin/admission-reviews", get(admin_list_admission_reviews))
        .route("/api/admin/admission-reviews/{id}/review", post(admin_review_admission))
        .route("/api/admin/annotations", get(admin_list_annotations).post(admin_upsert_annotation))
        .route("/api/admin/annotations/reannotate", post(admin_reannotate_annotations))
        .route("/api/admin/algorithm-weights", get(admin_get_algorithm_weights).post(admin_set_algorithm_weights))
        .route("/api/admin/search-tasks", get(admin_list_search_tasks))
        .route("/api/admin/search-tasks/{id}/events", get(admin_search_task_events))
        .route_layer(middleware::from_fn_with_state(state, require_admin))
}

/// Rejects requests without the correct `x-admin-token` header.
pub async fn require_admin(State(st): State<AdminState>, req: Request, next: Next) -> Response {
    let provided = req
        .headers()
        .get("x-admin-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if crate::token_matches(provided, &st.config.admin_api_token) {
        next.run(req).await
    } else {
        ApiError::new(StatusCode::UNAUTHORIZED, "invalid or missing x-admin-token").into_response()
    }
}

// ----------------------------------------------------------------------------
// Errors
// ----------------------------------------------------------------------------

pub struct ApiError {
    status: StatusCode,
    body: Value,
}

impl ApiError {
    fn new(status: StatusCode, msg: impl Into<String>) -> Self {
        Self {
            status,
            body: json!({ "error": msg.into() }),
        }
    }

    fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }

    fn not_found(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, msg)
    }

    fn conflict(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, msg)
    }
}

impl From<SousouError> for ApiError {
    fn from(e: SousouError) -> Self {
        match e {
            SousouError::InvalidCursor(m) => Self::bad_request(m),
            SousouError::NotFound(m) => Self::not_found(m),
            SousouError::InsufficientBalance { required, available } => Self {
                status: StatusCode::CONFLICT,
                body: json!({
                    "error": "insufficient balance",
                    "required_cents": required,
                    "available_cents": available,
                }),
            },
            other => Self::new(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

pub type ApiResult = std::result::Result<Json<Value>, ApiError>;

async fn audit(st: &AdminState, action: &str, target: &str, detail: Value) {
    if let Err(e) = st.engine.storage.append_audit_log(action, target, &detail).await {
        tracing::warn!("audit log write failed for {action} {target}: {e}");
    }
    info!(action, target, "admin action");
}

fn clamp_limit(limit: Option<usize>, default: usize, max: usize) -> usize {
    limit.unwrap_or(default).clamp(1, max)
}

/// `"all"` or empty means no filter.
fn status_filter(status: &Option<String>) -> Option<&str> {
    status.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != "all")
}

// ----------------------------------------------------------------------------
// Overview
// ----------------------------------------------------------------------------

async fn overview(State(st): State<AdminState>) -> ApiResult {
    let metrics = st.engine.storage.get_metrics().await?;
    let finance = st.engine.storage.finance_summary().await?;
    Ok(Json(json!({
        "metrics": metrics,
        "index_catalog": st.engine.catalog_persist_stats(),
        "finance": finance,
        "jobs": sousou_core::heartbeat::snapshot(),
        "bots": st.config.bot_endpoints.iter().map(|b| json!({
            "username": b.username,
            "mode": format!("{:?}", b.profile_mode),
        })).collect::<Vec<_>>(),
    })))
}

// ----------------------------------------------------------------------------
// Wallets & ledger
// ----------------------------------------------------------------------------

async fn enqueue_notify(
    st: &AdminState,
    uid: i64,
    template: &str,
    vars: serde_json::Value,
    dedupe_key: &str,
) {
    let preferred = st.config.bot_endpoints.first().map(|b| b.username.as_str());
    let Some(bot_username) =
        sousou_core::notify::system_notify_bot(st.engine.storage.as_ref(), preferred).await
    else {
        return;
    };
    let event = sousou_core::notify::NotifyEvent::new(template, vars, dedupe_key);
    let _ = sousou_core::notify::enqueue_notify_event(
        st.engine.storage.as_ref(),
        &bot_username,
        uid,
        &event,
    )
    .await;
}

/// 渠道（Bot）显示名：bot_instances.bot_name；env 主 Bot 无名字时回退 username。
async fn channel_names_map(st: &AdminState) -> HashMap<String, String> {
    let mut out: HashMap<String, String> = HashMap::new();
    for b in st.engine.storage.list_bot_instances().await.unwrap_or_default() {
        let key = b.bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        if !key.is_empty() && !b.bot_name.trim().is_empty() {
            out.insert(key, b.bot_name.trim().to_string());
        }
    }
    for ep in &st.config.bot_endpoints {
        let key = ep.username.trim().trim_start_matches('@').to_ascii_lowercase();
        out.entry(key).or_insert_with(|| ep.username.trim().trim_start_matches('@').to_string());
    }
    out
}

/// 用户展示资料（昵称 / @username）批量读取；无记录的用户不出现在 map 中。
async fn user_profiles_map(st: &AdminState, uids: &[i64]) -> HashMap<i64, TgUserProfile> {
    let mut ids: Vec<i64> = uids.iter().copied().filter(|u| *u > 0).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return HashMap::new();
    }
    st.engine.storage.get_user_profiles(&ids).await.unwrap_or_default()
}

fn profile_json(p: &TgUserProfile) -> Value {
    json!({ "username": p.username, "nickname": p.nickname })
}

fn peer_lifecycle_status(peer: &TgPeer, _review: Option<&AdmissionReview>) -> &'static str {
    if peer.is_indexed() { "indexed" } else { "hidden" }
}

/// 收录审核状态 = 审核流程状态（不含已通过：通过的行退出工作台；不含已下架：下架归可见性状态）。
fn review_lifecycle_status(_peer: Option<&TgPeer>, review: &AdmissionReview) -> &'static str {
    match review.flow_status.as_str() {
        "pending_review" => "pending_review",
        "pending_rating" => "pending_rating",
        "rejected" => "rejected",
        "human_rejected" => "human_rejected",
        _ => "pending_review",
    }
}

// ----------------------------------------------------------------------------
// Analytics & audit
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
struct AnalyticsParams {
    days: Option<u32>,
    top: Option<usize>,
}

async fn analytics(State(st): State<AdminState>, Query(p): Query<AnalyticsParams>) -> ApiResult {
    let report = st
        .engine
        .storage
        .query_analytics(p.days.unwrap_or(7), clamp_limit(p.top, 30, 200))
        .await?;
    Ok(Json(json!(report)))
}

async fn audit_log(State(st): State<AdminState>, Query(p): Query<ListParams>) -> ApiResult {
    let entries = st.engine.storage.list_audit_log(clamp_limit(p.limit, 100, 1000)).await?;
    Ok(Json(json!(entries)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_takedown_targets() {
        assert_eq!(parse_takedown_target("-1001234"), Some(TakedownTarget::PeerId(-1001234)));
        assert_eq!(parse_takedown_target("@spam_chan"), Some(TakedownTarget::Username("spam_chan".into())));
        assert_eq!(
            parse_takedown_target("https://t.me/spam_chan"),
            Some(TakedownTarget::Username("spam_chan".into()))
        );
        assert_eq!(
            parse_takedown_target("t.me/s/spam_chan/"),
            Some(TakedownTarget::Username("spam_chan".into()))
        );
        assert_eq!(
            parse_takedown_target("https://t.me/spam_chan/42?single"),
            Some(TakedownTarget::Message { username: "spam_chan".into(), message_id: 42 })
        );
        assert_eq!(parse_takedown_target("not a target!"), None);
        assert_eq!(parse_takedown_target(""), None);
    }
}


// ----------------------------------------------------------------------------
// Data-driven dimensions (R-15): categories / facets / quick_filters
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct DimensionQuery {
    pub vertical: Option<String>,
}

fn dimension_vertical(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

/// Public read: everything the bot / web / mini-app needs to render facets and tabs.
pub async fn public_dimensions(
    State(st): State<AdminState>,
    Query(q): Query<DimensionQuery>,
) -> ApiResult {
    let vertical = dimension_vertical(q.vertical.as_deref());
    let categories = st.engine.storage.list_categories(vertical).await?;
    let facets = st.engine.storage.list_facets(vertical).await?;
    let quick_filters = st.engine.storage.list_quick_filters(vertical).await?;
    Ok(Json(json!({
        "categories": categories,
        "facets": facets,
        "quick_filters": quick_filters,
    })))
}

async fn list_dimensions(State(st): State<AdminState>, Query(q): Query<DimensionQuery>) -> ApiResult {
    public_dimensions(State(st), Query(q)).await
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct CategoryReq {
    slug: String,
    name: String,
    #[serde(default)]
    parent_id: Option<i64>,
    #[serde(default)]
    vertical: String,
    #[serde(default)]
    sort: i32,
    #[serde(default = "default_true")]
    enabled: bool,
}

async fn upsert_category(State(st): State<AdminState>, Json(body): Json<CategoryReq>) -> ApiResult {
    let slug = body.slug.trim();
    let name = body.name.trim();
    if slug.is_empty() || name.is_empty() {
        return Err(ApiError::bad_request("slug and name are required"));
    }
    let saved = st
        .engine
        .storage
        .upsert_category(&Category {
            id: 0,
            slug: slug.to_string(),
            name: name.to_string(),
            parent_id: body.parent_id,
            vertical: body.vertical.trim().to_string(),
            sort: body.sort,
            enabled: body.enabled,
        })
        .await?;
    audit(
        &st,
        "dimensions.category.upsert",
        &format!("category:{}", saved.slug),
        json!({ "id": saved.id }),
    )
    .await;
    Ok(Json(json!({ "category": saved })))
}

#[derive(Deserialize)]
struct FacetReq {
    vertical: String,
    key: String,
    code: String,
    label: String,
    #[serde(default)]
    sort: i32,
    #[serde(default = "default_true")]
    enabled: bool,
}

async fn upsert_facet(State(st): State<AdminState>, Json(body): Json<FacetReq>) -> ApiResult {
    if body.vertical.trim().is_empty()
        || body.key.trim().is_empty()
        || body.code.trim().is_empty()
        || body.label.trim().is_empty()
    {
        return Err(ApiError::bad_request("vertical, key, code and label are required"));
    }
    let saved = st
        .engine
        .storage
        .upsert_facet(&Facet {
            id: 0,
            vertical: body.vertical.trim().to_string(),
            key: body.key.trim().to_string(),
            code: body.code.trim().to_string(),
            label: body.label.trim().to_string(),
            sort: body.sort,
            enabled: body.enabled,
        })
        .await?;
    audit(
        &st,
        "dimensions.facet.upsert",
        &format!("facet:{}:{}:{}", saved.vertical, saved.key, saved.code),
        json!({ "id": saved.id }),
    )
    .await;
    Ok(Json(json!({ "facet": saved })))
}

fn default_facet_key() -> String {
    "video".to_string()
}

#[derive(Deserialize)]
struct QuickFilterReq {
    #[serde(default)]
    vertical: String,
    #[serde(default = "default_facet_key")]
    facet_key: String,
    code: String,
    label: String,
    #[serde(default)]
    sort: i32,
    #[serde(default = "default_true")]
    enabled: bool,
}

async fn upsert_quick_filter(State(st): State<AdminState>, Json(body): Json<QuickFilterReq>) -> ApiResult {
    if body.code.trim().is_empty() || body.label.trim().is_empty() {
        return Err(ApiError::bad_request("code and label are required"));
    }
    let vertical = if body.vertical.trim().is_empty() {
        "video".to_string()
    } else {
        body.vertical.trim().to_string()
    };
    let saved = st
        .engine
        .storage
        .upsert_quick_filter(&QuickFilter {
            id: 0,
            vertical,
            facet_key: body.facet_key.trim().to_string(),
            code: body.code.trim().to_string(),
            label: body.label.trim().to_string(),
            sort: body.sort,
            enabled: body.enabled,
        })
        .await?;
    audit(
        &st,
        "dimensions.quick_filter.upsert",
        &format!("quick_filter:{}:{}:{}", saved.vertical, saved.facet_key, saved.code),
        json!({ "id": saved.id }),
    )
    .await;
    Ok(Json(json!({ "quick_filter": saved })))
}


// ----------------------------------------------------------------------------
// Keyword targeting (R-20..R-22): keywords + keyword_targets (paid / sort weights)
// ----------------------------------------------------------------------------

async fn list_target_keywords(State(st): State<AdminState>) -> ApiResult {
    let keywords = st.engine.storage.list_keywords(200).await?;
    Ok(Json(json!({ "keywords": keywords })))
}

#[derive(Deserialize)]
struct TargetKeywordReq {
    title: String,
    #[serde(default)]
    money_cents: i64,
    #[serde(default = "default_true")]
    enabled: bool,
}

async fn upsert_target_keyword(State(st): State<AdminState>, Json(body): Json<TargetKeywordReq>) -> ApiResult {
    let title = body.title.trim();
    if title.is_empty() {
        return Err(ApiError::bad_request("title is required"));
    }
    let saved = st.engine.storage.upsert_keyword(title, body.money_cents, body.enabled).await?;
    audit(&st, "keyword.target.upsert", &format!("keyword:{}", saved.id), json!({ "title": saved.title })).await;
    Ok(Json(json!({ "keyword": saved })))
}

#[derive(Deserialize)]
pub struct KeywordTargetQuery {
    pub keyword: Option<String>,
}

async fn list_keyword_targets_admin(
    State(st): State<AdminState>,
    Query(q): Query<KeywordTargetQuery>,
) -> ApiResult {
    let Some(keyword) = q.keyword.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(ApiError::bad_request("keyword query parameter is required"));
    };
    let targets = st.engine.storage.list_keyword_targets(keyword).await?;
    Ok(Json(json!({ "keyword": keyword, "targets": targets })))
}

#[derive(Deserialize)]
struct KeywordTargetReq {
    #[serde(default)]
    keyword_id: Option<i64>,
    #[serde(default)]
    keyword: Option<String>,
    peer_id: i64,
    #[serde(default)]
    sort: i32,
    #[serde(default)]
    paid_until: Option<chrono::DateTime<chrono::Utc>>,
}

async fn upsert_keyword_target_admin(
    State(st): State<AdminState>,
    Json(body): Json<KeywordTargetReq>,
) -> ApiResult {
    let keyword_id = if let Some(id) = body.keyword_id {
        id
    } else if let Some(title) = body.keyword.as_deref() {
        st.engine
            .storage
            .find_keyword(title.trim())
            .await?
            .map(|k| k.id)
            .ok_or_else(|| ApiError::not_found("keyword"))?
    } else {
        return Err(ApiError::bad_request("keyword_id or keyword is required"));
    };
    let saved = st
        .engine
        .storage
        .upsert_keyword_target(keyword_id, body.peer_id, body.sort, body.paid_until)
        .await?;
    audit(
        &st,
        "keyword.target.target.upsert",
        &format!("keyword_target:{}", saved.id),
        json!({ "keyword_id": saved.keyword_id, "peer_id": saved.peer_id, "sort": saved.sort }),
    )
    .await;
    Ok(Json(json!({ "target": saved })))
}

async fn delete_keyword_target_admin(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let deleted = st.engine.storage.delete_keyword_target(id).await?;
    if !deleted {
        return Err(ApiError::not_found(format!("keyword target {id}")));
    }
    audit(&st, "keyword.target.target.delete", &format!("keyword_target:{id}"), json!({})).await;
    Ok(Json(json!({ "deleted": true })))
}


/// 公开品牌配置（Bot / MiniApp / 后台壳层共用，只读）。
pub async fn public_brand(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_bot::brand::load(&st.engine).await;
    Ok(Json(json!({ "brand": brand })))
}

/// MiniApp 任务中心：当前 Telegram 用户的最近搜索任务（需 initData）。
pub async fn webapp_tasks(headers: HeaderMap, State(st): State<AdminState>) -> ApiResult {
    let Some(uid) = crate::webapp_session(&headers, &st).await.map(|s| s.uid) else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let tasks = sousou_bot::queries::user_search_tasks(&st.engine, uid, 30).await;
    let items: Vec<Value> = tasks
        .into_iter()
        .map(|t| {
            json!({
                "id": t.id,
                "keyword": t.keyword,
                "status": t.status,
                "result_count": t.result_count,
                "latency_ms": t.latency_ms,
                "entry_kind": t.entry_kind,
                "created_at": t.created_at,
            })
        })
        .collect();
    Ok(Json(json!({ "tasks": items })))
}

pub async fn public_menu(State(st): State<AdminState>) -> ApiResult {
    let items: Vec<MenuItem> = st
        .engine
        .storage
        .list_menu_items()
        .await?
        .into_iter()
        .filter(|m| m.enabled)
        .collect();
    let defs = st.engine.storage.list_ranking_defs().await?;
    let bot_username = st
        .config
        .bot_endpoints
        .iter()
        .find(|b| b.profile_mode == BotProfileMode::FullAccess)
        .or_else(|| st.config.bot_endpoints.first())
        .map(|b| b.username.clone());
    Ok(Json(json!({ "menu_items": items, "ranking_defs": defs, "bot_username": bot_username })))
}

/// Public: latest ranking snapshots + content boards (内容总榜及五类内容子榜).
pub async fn public_rankings(State(st): State<AdminState>) -> ApiResult {
    let defs = st.engine.storage.list_ranking_defs().await?;
    let mut out = Vec::new();
    for d in defs.into_iter().filter(|d| d.enabled) {
        let snapshot = st.engine.storage.get_ranking_snapshot(&d.key).await?;
        // 榜单管理的人工条目：算法后置前先作为公开榜单数据；hidden 的不返回。
        let entries: Vec<serde_json::Value> = st
            .engine
            .storage
            .list_ranking_entries(&d.key)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|e| !e.hidden)
            .map(|e| json!({
                "id": e.id,
                "target": e.target,
                "title": if e.title.is_empty() { e.target.clone() } else { e.title },
                "kind": e.kind,
                "sort": e.sort,
                "pinned": e.pinned,
                "score": e.score,
                "meta": e.meta,
            }))
            .collect();
        out.push(json!({ "def": d, "snapshot": snapshot, "entries": entries }));
    }

    // 内容总榜 + 五类子榜与 Bot 榜单页共用 sousou_core::build_content_boards（唯一实现）。
    let content_boards = build_content_boards(st.engine.storage.as_ref()).await;

    Ok(Json(json!({ "rankings": out, "content_boards": content_boards })))
}


// ---------------------------------------------------------------------------
// 热搜管理（后台）：内容分类 CRUD/排序 + 热搜词命中分类/状态/排序
// ---------------------------------------------------------------------------

// ----------------------------------------------------------------------------
// 统一收益引擎：规则配置与结算触发（唯一账本，见 docs/earning-contract.md）
// ----------------------------------------------------------------------------

pub async fn admin_get_earning_rules(State(st): State<AdminState>) -> ApiResult {
    let rules = load_rules(st.engine.storage.as_ref()).await?;
    let cursor = st
        .engine
        .storage
        .get_setting(EARNING_SETTLEMENT_CURSOR_KEY)
        .await?
        .and_then(|v| v.as_str().map(str::to_string));
    Ok(Json(json!({
        "rules": rules,
        "defaults": EarningRules::default(),
        "cursor": cursor,
    })))
}

pub async fn admin_set_earning_rules(
    State(st): State<AdminState>,
    Json(rules): Json<EarningRules>,
) -> ApiResult {
    validate_rules(&rules).map_err(|e| ApiError::bad_request(e.to_string()))?;
    save_rules(st.engine.storage.as_ref(), &rules).await?;
    audit(&st, "earning_rules.update", EARNING_RULES_KEY, json!(rules)).await;
    Ok(Json(json!({ "ok": true, "rules": rules })))
}

#[derive(Deserialize)]
pub struct SettleEarningsReq {
    pub day: Option<String>,
}

pub async fn admin_settle_earnings(
    State(st): State<AdminState>,
    Json(req): Json<SettleEarningsReq>,
) -> ApiResult {
    let summary = match req.day.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let day = parse_day(raw)
                .ok_or_else(|| ApiError::bad_request("day must be YYYY-MM-DD"))?;
            let rules = load_rules(st.engine.storage.as_ref()).await?;
            settle_earnings_day(st.engine.storage.as_ref(), &rules, day).await?
        }
        None => settle_earnings(st.engine.storage.as_ref(), Utc::now()).await?,
    };
    let ad_expired = expire_ad_orders(st.engine.storage.as_ref()).await.unwrap_or(0);
    let (ad_revenue_orders, ad_revenue_cents) =
        settle_ad_revenues_now(st.engine.storage.as_ref()).await.unwrap_or((0, 0));
    audit(
        &st,
        "earnings.settle",
        req.day.as_deref().unwrap_or("auto"),
        json!({
            "summary": summary,
            "ad_expired": ad_expired,
            "ad_revenue_orders": ad_revenue_orders,
            "ad_revenue_cents": ad_revenue_cents,
        }),
    )
    .await;
    Ok(Json(json!({
        "ok": true,
        "summary": summary,
        "ad_expired": ad_expired,
        "ad_revenue_orders": ad_revenue_orders,
        "ad_revenue_cents": ad_revenue_cents,
    })))
}
