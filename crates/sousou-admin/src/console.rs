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
use serde::{Deserialize, Serialize};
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
// Ads
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
struct ListParams {
    status: Option<String>,
    limit: Option<usize>,
}

// ----------------------------------------------------------------------------
// 统一广告系统：广告位目录（ad_slots）+ 广告订单状态机（ad_orders）
// ----------------------------------------------------------------------------

async fn admin_ad_options() -> ApiResult {
    let kinds: Vec<Value> = AD_KIND_OPTIONS
        .iter()
        .map(|(value, label)| {
            json!({
                "value": value,
                "label": label,
                "external": ad_kind_is_external(value),
                "requires_keyword": ad_kind_requires_keyword(value),
                "uses_keyword": ad_kind_uses_keyword(value),
            })
        })
        .collect();
    let statuses: Vec<Value> = AD_ORDER_STATUS_OPTIONS
        .iter()
        .map(|(value, label)| json!({ "value": value, "label": label }))
        .collect();
    Ok(Json(json!({ "kinds": kinds, "statuses": statuses })))
}

async fn admin_list_ad_slots(State(st): State<AdminState>) -> ApiResult {
    let slots = st.engine.storage.list_ad_slots(true).await?;
    Ok(Json(json!({ "slots": slots })))
}

async fn admin_upsert_ad_slot(
    State(st): State<AdminState>,
    Json(mut slot): Json<AdSlot>,
) -> ApiResult {
    if slot.slot_key.trim().is_empty() {
        if slot.id > 0 {
            return Err(ApiError::bad_request("更新广告位时 slot_key 不能为空"));
        }
        let suffix = uuid::Uuid::new_v4().simple().to_string();
        slot.slot_key = format!("{}_{}", slot.kind.trim(), &suffix[..8]);
    }
    validate_ad_slot(&slot).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let saving_id = slot.id;
    let saved = st
        .engine
        .storage
        .upsert_ad_slot(&slot)
        .await
        .map_err(map_ad_order_error)?;
    audit(
        &st,
        if saving_id > 0 { "ad_slot.update" } else { "ad_slot.create" },
        &format!("ad_slot:{}", saved.id),
        json!({ "slot_key": saved.slot_key, "kind": saved.kind, "enabled": saved.enabled }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "slot": saved })))
}

async fn admin_delete_ad_slot(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    if st.engine.storage.get_ad_slot(id).await?.is_none() {
        return Err(ApiError::not_found(format!("ad slot #{id}")));
    }
    let deleted = st.engine.storage.delete_ad_slot(id).await?;
    if !deleted {
        return Err(ApiError::conflict("广告位已有订单历史，不能删除，请改为停用"));
    }
    audit(&st, "ad_slot.delete", &format!("ad_slot:{id}"), json!({})).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
struct AdOrdersQuery {
    status: Option<String>,
    kind: Option<String>,
    owner: Option<i64>,
    q: Option<String>,
    limit: Option<usize>,
}

async fn admin_list_ad_orders(
    State(st): State<AdminState>,
    Query(q): Query<AdOrdersQuery>,
) -> ApiResult {
    let status = q.status.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != "all");
    let kind = q.kind.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != "all");
    let needle = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);
    let mut orders = st
        .engine
        .storage
        .list_ad_orders(status, q.owner.filter(|u| *u > 0), clamp_limit(q.limit, 200, 1000))
        .await?;
    if let Some(kind) = kind {
        orders.retain(|o| o.kind == kind);
    }
    if let Some(needle) = needle {
        orders.retain(|o| {
            o.title.to_lowercase().contains(&needle)
                || o.slot_name.to_lowercase().contains(&needle)
                || o.kind.to_lowercase().contains(&needle)
                || o.keyword.to_lowercase().contains(&needle)
                || o.target_url.to_lowercase().contains(&needle)
                || o.target_chat.to_lowercase().contains(&needle)
                || o.content.to_lowercase().contains(&needle)
                || o.owner_tg_uid.to_string().contains(&needle)
                || o.id.to_string() == needle.as_str()
        });
    }
    Ok(Json(json!(orders)))
}

#[derive(Deserialize)]
struct AdReviewReq {
    approve: bool,
    #[serde(default)]
    note: String,
}

fn map_ad_order_error(e: SousouError) -> ApiError {
    match e {
        SousouError::Config(msg) => ApiError::conflict(msg),
        other => other.into(),
    }
}

async fn try_deliver_external_ad(st: &AdminState, order: &AdOrder) -> AdOrder {
    let Some(ep) = st.config.bot_endpoints.first() else {
        return order.clone();
    };
    if ep.token.trim().is_empty() {
        return order.clone();
    }
    let pin = order.kind == AD_KIND_GROUP_PINNED_CAROUSEL;
    match sousou_bot::ads_delivery::deliver_ad_message(
        &ep.token,
        &order.target_chat,
        &order.slot_name,
        &order.title,
        &order.target_url,
        &order.content,
        pin,
    )
    .await
    {
        Ok(message_id) => match st.engine.storage.mark_ad_order_delivered(order.id, Some(message_id)).await {
            Ok(Some(updated)) => updated,
            _ => st.engine.storage.get_ad_order(order.id).await.ok().flatten().unwrap_or_else(|| order.clone()),
        },
        Err(err) => match st.engine.storage.mark_ad_order_delivery_issue(order.id, &err).await {
            Ok(Some(updated)) => updated,
            _ => st.engine.storage.get_ad_order(order.id).await.ok().flatten().unwrap_or_else(|| order.clone()),
        },
    }
}

async fn admin_review_ad_order(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<AdReviewReq>,
) -> ApiResult {
    if !body.approve && body.note.trim().is_empty() {
        return Err(ApiError::bad_request("驳回订单必须填写原因"));
    }
    let mut order = st
        .engine
        .storage
        .review_ad_order(id, body.approve, body.note.trim())
        .await
        .map_err(map_ad_order_error)?
        .ok_or_else(|| ApiError::not_found(format!("ad order #{id}")))?;
    if body.approve && order.status == AD_ORDER_DISPATCHING {
        order = try_deliver_external_ad(&st, &order).await;
    }
    audit(
        &st,
        if body.approve { "ad_order.approve" } else { "ad_order.reject" },
        &format!("ad_order:{id}"),
        json!({ "approve": body.approve, "note": body.note, "status": order.status }),
    )
    .await;
    Ok(Json(json!(order)))
}

#[derive(Deserialize, Default)]
struct AdDeliverReq {
    #[serde(default)]
    message_id: Option<i64>,
}

async fn admin_deliver_ad_order(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<AdDeliverReq>,
) -> ApiResult {
    let order = st
        .engine
        .storage
        .mark_ad_order_delivered(id, body.message_id.filter(|m| *m > 0))
        .await
        .map_err(map_ad_order_error)?
        .ok_or_else(|| ApiError::not_found(format!("ad order #{id}")))?;
    audit(
        &st,
        "ad_order.deliver",
        &format!("ad_order:{id}"),
        json!({ "message_id": body.message_id }),
    )
    .await;
    Ok(Json(json!(order)))
}

#[derive(Deserialize)]
struct AdIssueReq {
    error: String,
}

async fn admin_ad_order_issue(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<AdIssueReq>,
) -> ApiResult {
    if body.error.trim().is_empty() {
        return Err(ApiError::bad_request("请填写投放异常说明"));
    }
    let order = st
        .engine
        .storage
        .mark_ad_order_delivery_issue(id, body.error.trim())
        .await
        .map_err(map_ad_order_error)?
        .ok_or_else(|| ApiError::conflict("当前订单不在待投放状态"))?;
    audit(&st, "ad_order.issue", &format!("ad_order:{id}"), json!({ "error": body.error })).await;
    Ok(Json(json!(order)))
}

#[derive(Deserialize, Default)]
struct AdRefundReq {
    #[serde(default)]
    note: String,
}

async fn admin_refund_ad_order(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<AdRefundReq>,
) -> ApiResult {
    let order = st
        .engine
        .storage
        .refund_ad_order(id, body.note.trim())
        .await
        .map_err(map_ad_order_error)?
        .ok_or_else(|| ApiError::not_found(format!("ad order #{id}")))?;
    audit(&st, "ad_order.refund", &format!("ad_order:{id}"), json!({ "note": body.note })).await;
    Ok(Json(json!(order)))
}

// __AD_SLOT_ORDERS__

const PAYMENT_CHANNELS_KEY: &str = "payment_channels";

async fn payment_channel_view(st: &AdminState) -> Value {
    let configured = st.payment.is_some();
    let stored = st
        .engine
        .storage
        .get_setting(PAYMENT_CHANNELS_KEY)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let mut provider = st.config.payment_provider.clone();
    let mut display_name = String::new();
    let mut currency = st.config.epusdt_currency.clone();
    let mut token = st.config.epusdt_token.clone();
    let mut network = st.config.epusdt_network.clone();
    let mut fiat_per_usd = st.config.epusdt_fiat_per_usd;
    let mut min_cents = st.config.recharge_min_cents.max(1);
    let mut max_cents = st.config.recharge_max_cents.max(min_cents);
    let mut credit_mode = st.config.payment_credit_mode.clone();
    if let Some(payment) = &st.payment {
        provider = payment.provider().id().to_string();
        display_name = payment.provider().display_name().to_string();
        currency = payment.provider().currency().to_string();
        token = payment.provider().token().to_string();
        network = payment.provider().network().to_string();
        fiat_per_usd = payment.provider().fiat_per_usd();
        let s = payment.settings();
        min_cents = s.min_cents;
        max_cents = s.max_cents;
        credit_mode = match s.credit_mode {
            sousou_payments::CreditMode::Fiat => "fiat".to_string(),
            _ => "actual".to_string(),
        };
    }
    if let Some(v) = stored.get("min_cents").and_then(Value::as_i64) {
        min_cents = v.max(1);
    }
    if let Some(v) = stored.get("max_cents").and_then(Value::as_i64) {
        max_cents = v.max(min_cents);
    }
    if let Some(v) = stored.get("credit_mode").and_then(Value::as_str) {
        credit_mode = v.to_string();
    }
    let enabled = stored
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(configured);
    let notify_url = st
        .config
        .epusdt_notify_url
        .clone()
        .or_else(|| {
            st.config
                .public_base_url
                .as_ref()
                .map(|base| format!("{}/api/payments/epusdt/notify", base.trim_end_matches("/")))
        })
        .unwrap_or_default();
    json!({
        "provider": provider,
        "display_name": display_name,
        "runtime_configured": configured,
        "enabled": enabled,
        "min_cents": min_cents,
        "max_cents": max_cents,
        "credit_mode": credit_mode,
        "currency": currency,
        "token": token,
        "network": network,
        "fiat_per_usd": fiat_per_usd,
        "base_url": st.config.epusdt_base_url,
        "pid_configured": !st.config.epusdt_pid.trim().is_empty(),
        "secret_configured": !st.config.epusdt_secret_key.trim().is_empty(),
        "notify_url": notify_url,
        "redirect_url": st.config.epusdt_redirect_url,
        "legacy_webhook_enabled": st.config.payment_legacy_webhook_enabled,
    })
}

pub async fn admin_get_payment_channels(State(st): State<AdminState>) -> ApiResult {
    Ok(Json(json!({ "channel": payment_channel_view(&st).await })))
}

#[derive(Deserialize)]
pub struct PaymentChannelsReq {
    pub enabled: Option<bool>,
    pub min_cents: Option<i64>,
    pub max_cents: Option<i64>,
    pub credit_mode: Option<String>,
}

pub async fn admin_set_payment_channels(
    State(st): State<AdminState>,
    Json(body): Json<PaymentChannelsReq>,
) -> ApiResult {
    let stored = st
        .engine
        .storage
        .get_setting(PAYMENT_CHANNELS_KEY)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let mut merged = stored.as_object().cloned().unwrap_or_default();

    let mut min_cents = merged
        .get("min_cents")
        .and_then(Value::as_i64)
        .unwrap_or(st.config.recharge_min_cents.max(1));
    let mut max_cents = merged
        .get("max_cents")
        .and_then(Value::as_i64)
        .unwrap_or(st.config.recharge_max_cents.max(1));
    if let Some(min) = body.min_cents {
        min_cents = min;
    }
    if let Some(max) = body.max_cents {
        max_cents = max;
    }
    if min_cents < 1 {
        return Err(ApiError::bad_request("单笔充值下限必须大于 0"));
    }
    if max_cents < min_cents {
        return Err(ApiError::bad_request("单笔充值上限不能小于下限"));
    }
    merged.insert("min_cents".into(), json!(min_cents));
    merged.insert("max_cents".into(), json!(max_cents));

    if let Some(enabled) = body.enabled {
        if enabled && st.payment.is_none() {
            return Err(ApiError::bad_request(
                "无法启用：服务端未配置收款通道，请设置 PAYMENTS_ENABLED=true 与 EPUSDT_* 环境变量后重启",
            ));
        }
        merged.insert("enabled".into(), json!(enabled));
    }

    if let Some(mode) = body.credit_mode {
        let mode = mode.trim().to_ascii_lowercase();
        if mode != "actual" && mode != "fiat" {
            return Err(ApiError::bad_request("credit_mode 只能是 actual 或 fiat"));
        }
        merged.insert("credit_mode".into(), json!(mode));
    }

    let merged = Value::Object(merged);
    st.engine
        .storage
        .put_setting(PAYMENT_CHANNELS_KEY, &merged)
        .await?;
    audit(
        &st,
        "payment_channels.update",
        PAYMENT_CHANNELS_KEY,
        merged.clone(),
    )
    .await;
    Ok(Json(json!({ "ok": true, "channel": payment_channel_view(&st).await })))
}

// ----------------------------------------------------------------------------
// Wallets & ledger
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
struct UsersQuery {
    sort: Option<String>,
    channel: Option<String>,
    status: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

#[derive(Default, Serialize)]
struct AdminUserRow {
    tg_user_id: i64,
    ad_balance_cents: i64,
    earning_balance_cents: i64,
    total_balance_cents: i64,
    total_recharged_cents: i64,
    total_earned_cents: i64,
    search_count: i64,
    last_search_at: Option<chrono::DateTime<Utc>>,
    /// 该用户作为来源/受益人的频道数、群组数、创建的克隆 BOT 数（用户列表 x/x/x）。
    channel_count: usize,
    group_count: usize,
    bot_count: usize,
    ad_count: usize,
    recent_queries: Vec<String>,
    channel: String,
    banned: bool,
    ban_reason: String,
}

async fn admin_list_users(
    State(st): State<AdminState>,
    Query(q): Query<UsersQuery>,
) -> ApiResult {
    let limit = q.limit.unwrap_or(200).min(500);
    let sort = q.sort.as_deref().unwrap_or("balance_desc");
    let channel_filter = q
        .channel
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|v| !v.is_empty() && v != "all");
    let needle = q
        .q
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty());

    let wallets = st.engine.storage.list_wallets(2000).await?;
    let search_users = st.engine.storage.list_search_users(1000).await?;
    let ad_orders = st
        .engine
        .storage
        .list_ad_orders(None, None, 2000)
        .await
        .unwrap_or_default();
    let mut users: std::collections::HashMap<i64, AdminUserRow> = std::collections::HashMap::new();
    for w in wallets {
        let row = users.entry(w.tg_user_id).or_default();
        row.tg_user_id = w.tg_user_id;
        row.ad_balance_cents = w.ad_balance_cents;
        row.earning_balance_cents = w.earning_balance_cents;
        row.total_balance_cents = w.ad_balance_cents + w.earning_balance_cents;
        row.total_recharged_cents = w.total_recharged_cents;
        row.total_earned_cents = w.total_earned_cents;
    }
    for (uid, count, last) in search_users {
        let row = users.entry(uid).or_default();
        row.tg_user_id = uid;
        row.search_count = count;
        row.last_search_at = Some(last);
    }
    for order in ad_orders {
        if order.owner_tg_uid > 0 {
            let row = users.entry(order.owner_tg_uid).or_default();
            row.tg_user_id = order.owner_tg_uid;
            row.ad_count += 1;
        }
    }
    // 用户克隆 BOT：哪个用户克隆，哪个用户就是受益人；用户列表显示其创建的 BOT 数。
    for bot in st.engine.storage.list_bot_instances().await.unwrap_or_default() {
        if let Some(uid) = bot.owner_tg_uid.filter(|uid| *uid > 0) {
            let row = users.entry(uid).or_default();
            row.tg_user_id = uid;
            row.bot_count += 1;
        }
    }

    let channels = st
        .engine
        .storage
        .list_user_channels()
        .await
        .unwrap_or_default();
    let bans = st
        .engine
        .storage
        .list_user_bans()
        .await
        .unwrap_or_default();

    // 与频道群组页「来源」筛选同口径：提交人或群主归属即该用户的频道/群组；按频道与群组分开计数。
    let mut source_counts: std::collections::HashMap<i64, (usize, usize)> =
        std::collections::HashMap::new();
    let all_peers = st
        .engine
        .storage
        .search_peers_admin(None, None, 2000, 0)
        .await
        .unwrap_or_default();
    let all_reviews = st
        .engine
        .storage
        .list_admission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default();
    let all_settings = st
        .engine
        .storage
        .list_group_settings()
        .await
        .unwrap_or_default();
    let reviews_by_chat: std::collections::HashMap<i64, AdmissionReview> = all_reviews
        .into_iter()
        .map(|r| (r.chat_id, r))
        .collect();
    // 主体 join key 是公开用户名（peer.username ↔ group_settings.chat_username），
    // 不是 Telegram 会话 ID（group_settings.chat_id）。
    let settings_by_username: std::collections::HashMap<String, GroupSettings> = all_settings
        .into_iter()
        .filter_map(|g| {
                let key = g
                    .chat_username
                    .as_deref()
                    .map(|u| u.trim().trim_start_matches('@').to_ascii_lowercase())?;
                Some((key, g))
            })
        .collect();
    for view in all_peers {
        let peer_id = view.peer.id;
        let source = reviews_by_chat
            .get(&peer_id)
            .map(|r| r.submitted_by)
            .filter(|uid| *uid > 0)
            .or_else(|| {
                view.peer
                    .username
                    .as_deref()
                    .and_then(|u| {
                        settings_by_username
                            .get(&u.trim().trim_start_matches('@').to_ascii_lowercase())
                    })
                    .map(|g| g.owner_tg_uid)
                    .filter(|uid| *uid > 0)
            });
        if let Some(uid) = source {
            let counts = source_counts.entry(uid).or_default();
            match view.peer.peer_type.trim().to_ascii_lowercase().as_str() {
                "channel" => counts.0 += 1,
                _ => counts.1 += 1,
            }
        }
    }

    for row in users.values_mut() {
        row.channel = channels.get(&row.tg_user_id).cloned().unwrap_or_default();
        if let Some(ban) = bans
            .iter()
            .find(|b| b.tg_user_id == row.tg_user_id && b.active)
        {
            row.banned = true;
            row.ban_reason = ban.reason.clone();
        }
    }

    let channel_names = channel_names_map(&st).await;
    let user_profiles = user_profiles_map(&st, &users.keys().copied().collect::<Vec<_>>()).await;
    let available_channels: Vec<String> = {
        let mut set = std::collections::BTreeSet::new();
        for row in users.values() {
            let ch = row.channel.trim().trim_start_matches('@').to_string();
            if !ch.is_empty() {
                set.insert(ch);
            }
        }
        set.into_iter().collect()
    };

    let mut rows: Vec<AdminUserRow> = users
        .into_values()
        .filter(|row| {
            if let Some(ch) = channel_filter.as_deref() {
                if row.channel.trim().trim_start_matches('@').to_ascii_lowercase() != ch {
                    return false;
                }
            }
            if let Some(stf) = status_filter.as_deref() {
                match stf {
                    "normal" if row.banned => return false,
                    "banned" if !row.banned => return false,
                    "normal" | "banned" => {}
                    _ => {}
                }
            }
            if let Some(nd) = needle.as_deref() {
                let prof = user_profiles.get(&row.tg_user_id);
                let hay = format!(
                    "{} {} {} {}",
                    row.tg_user_id,
                    row.channel,
                    prof.map(|p| p.username.as_str()).unwrap_or(""),
                    prof.map(|p| p.nickname.as_str()).unwrap_or(""),
                )
                .to_ascii_lowercase();
                if !hay.contains(nd) {
                    return false;
                }
            }
            true
        })
        .collect();
    match sort {
        "balance_asc" => rows.sort_by_key(|r| r.total_balance_cents),
        "recent" => rows.sort_by(|a, b| b.last_search_at.cmp(&a.last_search_at)),
        "searches" => rows.sort_by(|a, b| b.search_count.cmp(&a.search_count)),
        "id" => rows.sort_by_key(|r| r.tg_user_id),
        _ => rows.sort_by(|a, b| b.total_balance_cents.cmp(&a.total_balance_cents)),
    }
    rows.truncate(limit);
    for row in &mut rows {
        row.recent_queries = st
            .engine
            .storage
            .get_user_recent_queries(row.tg_user_id, 8)
            .await
            .unwrap_or_default();
        let (channels, groups) = source_counts
            .get(&row.tg_user_id)
            .copied()
            .unwrap_or((0, 0));
        row.channel_count = channels;
        row.group_count = groups;
    }
    let users = rows
        .into_iter()
        .map(|r| {
            let roles = json!({
                "advertiser": r.ad_count > 0,
                "group_owner": r.channel_count + r.group_count > 0,
                "bot_cloner": r.bot_count > 0,
                "searcher": r.search_count > 0,
            });
            let mut value = serde_json::to_value(&r).unwrap_or_else(|_| json!({}));
            value["roles"] = roles;
            value["status"] = json!(if r.banned { "banned" } else { "normal" });
            value["profile"] = user_profiles
                .get(&r.tg_user_id)
                .map(profile_json)
                .unwrap_or(Value::Null);
            value["channel_name"] = json!(channel_names
                .get(&r.channel.trim().trim_start_matches('@').to_ascii_lowercase())
                .cloned()
                .unwrap_or_default());
            value
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({
        "users": users,
        "sort": sort,
        "channels": available_channels,
    })))
}

#[derive(Deserialize)]
struct SetUserBanReq {
    banned: bool,
    #[serde(default)]
    reason: String,
}

async fn admin_set_user_ban(
    State(st): State<AdminState>,
    Path(uid): Path<i64>,
    Json(body): Json<SetUserBanReq>,
) -> ApiResult {
    let reason = body.reason.trim().to_string();
    let ban = st
        .engine
        .storage
        .upsert_user_ban(&UserBan {
            tg_user_id: uid,
            active: body.banned,
            reason: reason.clone(),
            banned_by: "admin".to_string(),
            banned_at: None,
            updated_at: None,
        })
        .await?;
    if body.banned {
        enqueue_notify(
            &st,
            uid,
            "user_banned",
            json!({ "原因": reason }),
            &format!("user_ban:{uid}:{}", ban.banned_at.map(|t| t.timestamp()).unwrap_or(0)),
        )
        .await;
    } else {
        enqueue_notify(
            &st,
            uid,
            "user_unbanned",
            json!({}),
            &format!("user_unban:{uid}:{}", ban.updated_at.map(|t| t.timestamp()).unwrap_or(0)),
        )
        .await;
    }
    audit(
        &st,
        if body.banned { "user.ban" } else { "user.unban" },
        &format!("user:{uid}"),
        json!({ "active": ban.active, "reason": reason }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "ban": ban })))
}

/// 频道群组状态 = 全局可见性两态（已索引 / 已隐藏）。


/// 通知层：系统事件触发的主动推送统一入 `bot_jobs`（`job_kind = "notify"`）。
/// 发送 Bot 取主 Bot（env 首个端点）；同一事件用事件身份做 dedupe_key，重复触发只发一次。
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

/// 通知模板（默认 + 覆盖值）给后台编辑页。
async fn notify_templates_view(st: &AdminState) -> Vec<Value> {
    let overrides = sousou_bot::notify::load_overrides(st.engine.storage.as_ref()).await;
    sousou_bot::notify::TEMPLATES
        .iter()
        .map(|t| {
            let effective = sousou_bot::notify::effective_template(t.key, &overrides);
            json!({
                "key": t.key,
                "label": t.label,
                "description": t.description,
                "default": t.default,
                "effective": effective,
                "overridden": overrides.get(t.key).is_some_and(|v| !v.trim().is_empty()),
                "vars": t.vars,
            })
        })
        .collect()
}

#[derive(Deserialize)]
pub struct NotifyTemplatesReq {
    /// key → 模板文本；空串表示恢复默认。
    #[serde(default)]
    pub templates: std::collections::BTreeMap<String, String>,
}

pub async fn admin_get_notify_templates(State(st): State<AdminState>) -> ApiResult {
    Ok(Json(json!({
        "templates": notify_templates_view(&st).await,
        "brand": sousou_bot::brand::load(&st.engine).await,
    })))
}

pub async fn admin_set_notify_templates(
    State(st): State<AdminState>,
    Json(body): Json<NotifyTemplatesReq>,
) -> ApiResult {
    // 校验：key 必须存在、变量必须合法；空串 = 恢复默认（从覆盖值中移除）。
    let mut merged: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for (key, text) in &body.templates {
        let Some(spec) = sousou_bot::notify::spec(key) else {
            return Err(ApiError::bad_request(format!("未知通知模板 {key}")));
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > 2000 {
            return Err(ApiError::bad_request(format!("模板 {} 过长（最多 2000 字）", spec.label)));
        }
        sousou_bot::notify::validate(key, trimmed).map_err(ApiError::bad_request)?;
        merged.insert(key.clone(), trimmed.to_string());
    }
    st.engine
        .storage
        .put_setting(sousou_bot::notify::SETTINGS_KEY, &json!(merged))
        .await?;
    audit(&st, "notify_templates.update", "notify_templates", json!({ "keys": merged.keys().collect::<Vec<_>>() })).await;
    Ok(Json(json!({ "ok": true, "templates": notify_templates_view(&st).await })))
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

async fn list_wallets(State(st): State<AdminState>, Query(p): Query<ListParams>) -> ApiResult {
    let wallets = st.engine.storage.list_wallets(clamp_limit(p.limit, 100, 500)).await?;
    Ok(Json(json!(wallets)))
}

async fn wallet_detail(State(st): State<AdminState>, Path(uid): Path<i64>) -> ApiResult {
    let wallet = st.engine.storage.get_wallet(uid).await?;
    let transactions = st.engine.storage.list_wallet_transactions(Some(uid), 100).await?;
    let withdrawals = st.engine.storage.list_withdrawals(None, Some(uid), 50).await?;
    Ok(Json(json!({
        "wallet": wallet,
        "transactions": transactions,
        "withdrawals": withdrawals,
    })))
}

#[derive(Deserialize)]
struct AdjustReq {
    balance: BalanceKind,
    /// Signed: positive credits (manual top-up), negative debits.
    amount_cents: i64,
    memo: String,
    /// Client-chosen idempotency key so a double-submitted form applies once.
    request_id: Option<String>,
}

async fn adjust_wallet(
    State(st): State<AdminState>,
    Path(uid): Path<i64>,
    Json(body): Json<AdjustReq>,
) -> ApiResult {
    if body.amount_cents == 0 || body.amount_cents.abs() > MAX_ADJUST_CENTS {
        return Err(ApiError::bad_request(format!(
            "amount_cents must be non-zero and within ±{MAX_ADJUST_CENTS}"
        )));
    }
    let memo = body.memo.trim();
    if memo.is_empty() {
        return Err(ApiError::bad_request("memo is required for manual adjustments"));
    }
    let request_id = body
        .request_id
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty() && r.len() <= 100)
        .map(str::to_string)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let tx_id = format!("admin:{request_id}");
    let wallet = st
        .engine
        .storage
        .adjust_wallet(uid, body.balance, body.amount_cents, &tx_id, memo)
        .await?;
    audit(
        &st,
        "wallet.adjust",
        &format!("user:{uid}"),
        json!({
            "balance": body.balance,
            "amount_cents": body.amount_cents,
            "memo": memo,
            "tx_id": tx_id,
        }),
    )
    .await;
    Ok(Json(json!({ "tx_id": tx_id, "wallet": wallet })))
}

#[derive(Deserialize)]
struct TxParams {
    uid: Option<i64>,
    limit: Option<usize>,
}

async fn list_transactions(State(st): State<AdminState>, Query(p): Query<TxParams>) -> ApiResult {
    let txs = st
        .engine
        .storage
        .list_wallet_transactions(p.uid, clamp_limit(p.limit, 100, 1000))
        .await?;
    Ok(Json(json!(txs)))
}

// ----------------------------------------------------------------------------
// Withdrawals
// ----------------------------------------------------------------------------

async fn list_withdrawals(State(st): State<AdminState>, Query(p): Query<ListParams>) -> ApiResult {
    let list = st
        .engine
        .storage
        .list_withdrawals(status_filter(&p.status), None, clamp_limit(p.limit, 100, 500))
        .await?;
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
struct PaidReq {
    payout_tx_hash: String,
}

async fn mark_withdrawal_paid(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<PaidReq>,
) -> ApiResult {
    let hash = body.payout_tx_hash.trim();
    if hash.is_empty() || hash.len() > 200 {
        return Err(ApiError::bad_request("payout_tx_hash is required"));
    }
    let req = st.engine.storage.complete_withdrawal(id, hash).await?;
    enqueue_notify(
        &st,
        req.tg_user_id,
        "withdrawal_paid",
        json!({
            "金额": format!("{:.2}", req.amount_cents as f64 / 100.0),
            "链": req.chain,
            "哈希": hash,
        }),
        &format!("withdrawal:{id}:paid"),
    )
    .await;
    audit(
        &st,
        "withdrawal.paid",
        &format!("withdrawal:{id}"),
        json!({ "payout_tx_hash": hash, "amount_cents": req.amount_cents, "tg_user_id": req.tg_user_id }),
    )
    .await;
    Ok(Json(json!(req)))
}

#[derive(Deserialize)]
struct RejectReq {
    reason: String,
}

async fn reject_withdrawal(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<RejectReq>,
) -> ApiResult {
    let reason = body.reason.trim();
    if reason.is_empty() {
        return Err(ApiError::bad_request("reason is required"));
    }
    let req = st.engine.storage.reject_withdrawal(id, reason).await?;
    enqueue_notify(
        &st,
        req.tg_user_id,
        "withdrawal_rejected",
        json!({
            "金额": format!("{:.2}", req.amount_cents as f64 / 100.0),
            "原因": reason,
        }),
        &format!("withdrawal:{id}:rejected"),
    )
    .await;
    audit(
        &st,
        "withdrawal.reject",
        &format!("withdrawal:{id}"),
        json!({ "reason": reason, "refunded_cents": req.amount_cents, "tg_user_id": req.tg_user_id }),
    )
    .await;
    Ok(Json(json!(req)))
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
