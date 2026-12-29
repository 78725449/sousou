//! Admin console API (`/api/admin/*`): ad review, wallet ledger, withdrawals,
//! moderation (reports, takedown, peers, blacklist), analytics and audit trail.
//! Every route here sits behind [`require_admin`].

use crate::AdminState;
use chrono::Utc;
use axum::{
    extract::{Query, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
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
mod dimensions;
mod keyword_targets;
mod public_api;
mod bots_directory;
mod bots_instances;
mod bots_profile;
mod bots_view;
mod moderation_takedown;
mod peers_settings;
mod ranking_recompute;
mod ranking_weights;
pub use dimensions::{public_dimensions, DimensionQuery};
pub use public_api::{public_brand, public_menu, public_rankings, webapp_tasks};
pub use dimensions::default_true;
use dimensions::{list_dimensions, upsert_category, upsert_facet, upsert_quick_filter};
use keyword_targets::{
    delete_keyword_target_admin, list_keyword_targets_admin, list_target_keywords,
    upsert_keyword_target_admin, upsert_target_keyword,
};
use users::{
    admin_get_notify_templates, admin_list_users, admin_set_notify_templates, admin_set_user_ban,
};
use finance::{
    adjust_wallet, issue_withdrawal_confirm_token, list_transactions, list_wallets,
    list_withdrawals, mark_withdrawal_paid, reject_withdrawal, wallet_detail,
};
use ads::{
    admin_ad_options, admin_ad_order_issue, admin_delete_ad_slot, admin_deliver_ad_order,
    admin_get_payment_channels, admin_list_ad_orders, admin_list_ad_slots, admin_refund_ad_order,
    admin_review_ad_order, admin_set_payment_channels, admin_upsert_ad_slot, ListParams,
};
pub use admission::{apply_group_indexing, ApplyIndexingReq};
use peers::admin_list_peers;
use peers_settings::{
    admin_claim_peer, admin_quick_peer, admin_update_peer_settings,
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
use platform::{admin_bot_simulate, admin_get_brand};
pub use moderation::{parse_takedown_target, TakedownTarget};
use moderation::{list_peers, list_reports, resolve_report, review_peer, takedown};
pub use agents::{
    agent_claim_task, agent_complete_task, agent_heartbeat, AgentClaimReq, AgentCompleteReq,
    AgentHeartbeatReq,
};
use agents::list_collector_nodes_admin;
use menu::{
    admin_add_nav_button, admin_create_menu, admin_delete_entry, admin_delete_nav_button,
    admin_get_menu, admin_list_commands, admin_list_menu_revisions, admin_list_menus,
    admin_patch_nav_button, admin_preview_bot_menu, admin_publish_menu, admin_put_entry,
    admin_put_override, admin_rollback_menu, admin_update_menu_brand,
};
pub use webapp::{
    webapp_delete_bot, webapp_list_bots, webapp_rename_bot, webapp_set_bot_active,
};
pub use bots_view::{BotActiveReq, BotNameReq};
use bots::{
    admin_bind_bot_instance, admin_bind_bot_menu, admin_bot_instance_growth,
    admin_delete_bot_instance, admin_get_bot_profile, admin_list_bot_instances,
    admin_list_cloned_bots, admin_rename_bot_instance, admin_set_bot_instance_active,
    admin_set_bot_profile, admin_sync_bot_instance_profile,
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
        .route("/api/admin/adapter-health", get(admin_list_adapter_health))
        .route("/api/admin/adapter-health/reset", post(admin_reset_adapter_health))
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
        // X-7：高危资金写操作两阶段确认——先领一次性令牌，再带 confirm_token 调 /paid。
        .route(
            "/api/admin/withdrawals/{id}/confirm-token",
            post(issue_withdrawal_confirm_token),
        )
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
        .route("/api/admin/index/facets", get(index_facets))
        .route("/api/admin/index/reconcile", get(index_reconcile))
        .route("/api/admin/trends", get(trends))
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
        .route("/api/admin/menu-preview", get(admin_preview_bot_menu))
        // 命令目录（§13.3 左列）：代码注册表的只读投影。
        .route("/api/admin/commands", get(admin_list_commands))
        // 菜单 = 品牌：品牌配置 + 覆盖 / 按钮 / 入口 + 发布快照（§13.3）。
        .route("/api/admin/menus", get(admin_list_menus).post(admin_create_menu))
        .route("/api/admin/menus/{id}", get(admin_get_menu))
        .route("/api/admin/menus/{id}/brand", post(admin_update_menu_brand))
        .route("/api/admin/menus/{id}/overrides", put(admin_put_override))
        .route("/api/admin/menus/{id}/nav-buttons", post(admin_add_nav_button))
        .route(
            "/api/admin/menus/{id}/nav-buttons/{button_id}",
            patch(admin_patch_nav_button).delete(admin_delete_nav_button),
        )
        .route(
            "/api/admin/menus/{id}/entries/{kind}",
            put(admin_put_entry).delete(admin_delete_entry),
        )
        .route("/api/admin/menus/{id}/publish", post(admin_publish_menu))
        .route("/api/admin/menus/{id}/rollback", post(admin_rollback_menu))
        .route("/api/admin/menus/{id}/revisions", get(admin_list_menu_revisions))
        // 品牌写入口已迁到 menus：这里只保留主品牌只读查询。
        .route("/api/admin/brand", get(admin_get_brand))
        .route("/api/admin/notify-templates", get(admin_get_notify_templates).post(admin_set_notify_templates))
        .route("/api/admin/bot-profile", get(admin_get_bot_profile).post(admin_set_bot_profile))
        .route(
            "/api/admin/bot-instances",
            get(admin_list_bot_instances).post(admin_bind_bot_instance),
        )
        .route("/api/admin/bot-instances/{username}", delete(admin_delete_bot_instance))
        .route("/api/admin/bot-instances/{username}/name", post(admin_rename_bot_instance))
        .route("/api/admin/bot-instances/{username}/active", post(admin_set_bot_instance_active))
        .route("/api/admin/bot-instances/{username}/menu", post(admin_bind_bot_menu))
        .route("/api/admin/bot-instances/{username}/sync-profile", post(admin_sync_bot_instance_profile))
        .route(
            "/api/admin/bot-instances/{username}/growth",
            get(admin_bot_instance_growth),
        )
        .route("/api/admin/cloned-bots", get(admin_list_cloned_bots))
        .route("/api/admin/discovery/metrics", get(admin_discovery_metrics))
        .route("/api/admin/bot-simulate", post(admin_bot_simulate))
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

async fn overview(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let metrics = st.engine.storage.get_metrics().await?;
    let finance = st.engine.storage.finance_summary().await?;
    // 控制中心「今日核心指标」：北京时间自然日日序列（含今天，升序补零）。
    // `?days=1|7|30` 由前端时间范围切换器传；缺省/非法值回 7。
    // 失败时不拖垮整个 overview —— 日序列只是增强项。
    let days = q
        .get("days")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|d| matches!(d, 1 | 7 | 30))
        .unwrap_or(7);
    let daily_stats = st
        .engine
        .storage
        .console_daily_stats(days)
        .await
        .unwrap_or_default();
    Ok(Json(json!({
        "metrics": metrics,
        "search_runtime": st.engine.search_runtime_metrics(),
        "discovery_runtime": sousou_core::discovery_runtime_metrics(),
        "index_catalog": st.engine.catalog_persist_stats().await,
        "finance": finance,
        "daily_stats": daily_stats,
        "jobs": sousou_core::heartbeat::snapshot(),
        "bots": st.config.bot_endpoints.iter().map(|b| json!({
            "username": b.username,
            "mode": format!("{:?}", b.profile_mode),
        })).collect::<Vec<_>>(),
    })))
}

async fn admin_list_adapter_health(State(st): State<AdminState>) -> ApiResult {
    let adapters = st.engine.storage.list_adapter_health().await?;
    Ok(Json(json!({ "adapters": adapters })))
}

#[derive(Deserialize)]
struct ResetAdapterHealthReq {
    adapter_key: String,
}

/// 人工恢复：清空熔断/探针并回到 healthy；只允许重置已存在的适配器行。
async fn admin_reset_adapter_health(
    State(st): State<AdminState>,
    Json(body): Json<ResetAdapterHealthReq>,
) -> ApiResult {
    let key = body.adapter_key.trim();
    if key.is_empty() {
        return Err(ApiError::bad_request("adapter_key is required"));
    }
    let Some(before) = st.engine.storage.get_adapter_health(key).await? else {
        return Err(ApiError::not_found(format!("unknown adapter_key: {key}")));
    };
    let health = st
        .engine
        .storage
        .reset_adapter_health(key, "admin-console")
        .await?;
    audit(
        &st,
        "adapter_health.reset",
        key,
        json!({
            "from": before.state.as_str(),
            "to": health.state.as_str(),
            "previous_failures": before.consecutive_failures,
        }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "health": health })))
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
    let days = p.days.unwrap_or(7);
    let report = st
        .engine
        .storage
        .query_analytics(days, clamp_limit(p.top, 30, 200))
        .await?;
    let since = Utc::now() - chrono::Duration::days(days.max(1) as i64);
    let events = st
        .engine
        .storage
        .list_traffic_events_since(since, 100_000)
        .await
        .unwrap_or_default();
    let funnel = summarize_traffic_funnel(&events);
    let natural = &funnel.natural_results;
    let mut body = serde_json::to_value(report).unwrap_or_else(|_| json!({}));
    body["funnel"] = json!({
        "served": natural.served,
        "impression": natural.impressions,
        "click": natural.clicks,
        "impression_rate": natural.impression_rate(),
        "click_observable": false,
        "click_rate": Value::Null,
        "inline_chosen": funnel.total_inline_chosen(),
        "miniapp_like": funnel.total_miniapp_like(),
        "miniapp_result_open": funnel.total_miniapp_result_opens(),
        "ad_click": funnel.ads.clicks,
        "deep_link_click": funnel.deep_link_clicks(),
        "ads": {
            "impressions": funnel.ads.impressions,
            "clicks": funnel.ads.clicks,
            "click_rate": funnel.ads.click_rate(),
        },
        "surfaces": funnel.surfaces,
    });
    Ok(Json(body))
}

#[derive(Deserialize)]
struct TrendParams {
    window: Option<String>,
    top: Option<usize>,
}

async fn trends(
    State(st): State<AdminState>,
    Query(p): Query<TrendParams>,
) -> ApiResult {
    let window = match p.window.as_deref() {
        Some(raw) => HotWindow::from_code(raw).ok_or_else(|| {
            ApiError::bad_request(format!(
                "unsupported trend window: {raw}; expected today/3d/7d/month/3m"
            ))
        })?,
        None => HotWindow::DEFAULT,
    };
    let mut report = st.engine.trend_report(window, Utc::now()).await?;
    let top = clamp_limit(p.top, 30, 100);
    report.demand.rows.truncate(top);
    report.supply.rows.truncate(top);
    Ok(Json(json!(report)))
}

async fn index_facets(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let field = q.get("field").map(String::as_str).unwrap_or("category");
    if !crate::INDEX_FACET_FIELDS.contains(&field) {
        return Err(ApiError::bad_request(format!(
            "unsupported facet field; expected one of {}",
            crate::INDEX_FACET_FIELDS.join(", ")
        )));
    }
    let counts = st.engine.facet_counts(field).await?;
    Ok(Json(json!({ "field": field, "counts": counts })))
}

#[derive(Deserialize, Default)]
struct IndexReconcileQuery {
    peer_id: Option<i64>,
    #[serde(default)]
    only_drift: bool,
    limit: Option<usize>,
}

async fn index_reconcile(
    State(st): State<AdminState>,
    Query(q): Query<IndexReconcileQuery>,
) -> ApiResult {
    let peer_ids = q.peer_id.map(|id| vec![id]);
    let mut report = st
        .engine
        .reconcile_peer_index(peer_ids.as_deref())
        .await?;
    if q.only_drift {
        report
            .items
            .retain(|item| item.status != IndexReconcileStatus::Ok);
    }
    let limit = clamp_limit(q.limit, 100, 1000);
    let truncated = report.items.len() > limit;
    report.items.truncate(limit);
    let returned = report.items.len();
    Ok(Json(json!({
        "index_name": report.index_name,
        "doc_mapping_version": report.doc_mapping_version,
        "generated_at": report.generated_at,
        "db_peers": report.db_peers,
        "index_peers": report.index_peers,
        "db_indexed_docs": report.db_indexed_docs,
        "index_indexed_docs": report.index_indexed_docs,
        "index_delta": report.index_delta,
        "drift_peers": report.drift_peers,
        "returned": returned,
        "truncated": truncated,
        "items": report.items,
    })))
}

async fn audit_log(State(st): State<AdminState>, Query(p): Query<ListParams>) -> ApiResult {
    let entries = st.engine.storage.list_audit_log(clamp_limit(p.limit, 100, 1000)).await?;
    Ok(Json(json!(entries)))
}

/// 以主体（TgPeer.id）解析对应的 Bot 群设置：公开用户名是规范 join key，
/// 找不到时再退回按会话 ID 直查（兼容尚无用户名的历史行）。
pub(super) async fn group_settings_for_peer(
    storage: &dyn sousou_core::StorageRepository,
    peer_id: i64,
) -> Option<GroupSettings> {
    if let Some(peer) = storage.get_peer(peer_id).await.ok().flatten() {
        if let Some(uname) = peer.username.as_deref() {
            if let Some(gs) = storage
                .find_group_settings_by_username(uname)
                .await
                .ok()
                .flatten()
            {
                return Some(gs);
            }
        }
    }
    storage.get_group_settings(peer_id).await.ok().flatten()
}

pub(super) fn submission_capabilities(gs: Option<&GroupSettings>) -> Vec<Value> {
    let flag = |key: &str, label: &str, on: bool| json!({ "key": key, "label": label, "on": on });
    match gs {
        Some(g) => {
            let cap = |key: &str| g.capabilities.get(key).and_then(Value::as_bool);
            vec![
                flag("group_search", "群内搜索", cap("group_search").unwrap_or(g.search_enabled && g.trigger_mode != "off")),
                flag("self_promo", "自荐", cap("self_promo").unwrap_or(g.self_promo_enabled)),
                flag("timed_ads", "定时广告", g.timed_ads.is_some()),
                flag("welcome", "欢迎语", g.welcome_config.is_some()),
                flag("captcha", "入群验证", g.captcha_enabled),
                flag("ad_top", "置顶广告", cap("ad_top").unwrap_or(false)),
                flag("cross_promo", "互推", cap("cross_promo").unwrap_or(false)),
                flag("boost", "助力", cap("boost").unwrap_or(false)),
            ]
        }
        None => Vec::new(),
    }
}

pub(super) fn merge_submission_snapshot(existing: &Value, fallback: Value) -> Value {
    let mut out = match existing {
        Value::Object(map) => map.clone(),
        _ => serde_json::Map::new(),
    };
    if let Value::Object(fb) = fallback {
        for (k, v) in fb {
            out.entry(k).or_insert(v);
        }
    }
    Value::Object(out)
}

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
