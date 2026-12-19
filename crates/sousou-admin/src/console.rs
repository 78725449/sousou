//! Admin console API (`/api/admin/*`): ad review, wallet ledger, withdrawals,
//! moderation (reports, takedown, peers, blacklist), analytics and audit trail.
//! Every route here sits behind [`require_admin`].

use crate::AdminState;
use chrono::{DateTime, Utc};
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
use std::collections::{HashMap, HashSet};
use sousou_algo::{keywords, rankings as rank_algo, SafetySentinel};
use sousou_core::*;
use sousou_crawler::SnowballTarget;
use tracing::info;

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
        .route("/api/admin/discovery/harvest", post(harvest_discovery_links_admin))
        .route("/api/admin/federation/snapshots", post(create_federation_snapshot))
        .route("/api/admin/federation/snapshot", get(get_federation_snapshot_admin))
        .route("/api/admin/collector/nodes", get(list_collector_nodes_admin))
        .route("/api/admin/menu-items", get(list_menu_items_admin).post(upsert_menu_item_admin))
        .route("/api/admin/menu-root", get(get_menu_root_admin).post(set_menu_root_admin))
        .route("/api/admin/menu-preview", get(preview_menu_admin))
        .route("/api/admin/brand", get(admin_get_brand).post(admin_set_brand))
        .route("/api/admin/bot-profile", get(admin_get_bot_profile).post(admin_set_bot_profile))
        .route(
            "/api/admin/bot-instances",
            get(admin_list_bot_instances).post(admin_bind_bot_instance),
        )
        .route("/api/admin/bot-instances/{username}", delete(admin_delete_bot_instance))
        .route("/api/admin/bot-instances/{username}/name", post(admin_rename_bot_instance))
        .route("/api/admin/bot-instances/{username}/active", post(admin_set_bot_instance_active))
        .route("/api/admin/bot-instances/{username}/sync-profile", post(admin_sync_bot_instance_profile))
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
        .route("/api/admin/submission-reviews", get(admin_list_submission_reviews))
        .route("/api/admin/submission-reviews/{id}/review", post(admin_review_submission))
        .route("/api/admin/algorithm-weights", get(admin_get_algorithm_weights).post(admin_set_algorithm_weights))
        .route(
            "/api/admin/collection-sources",
            get(admin_list_collection_sources).post(admin_upsert_collection_source),
        )
        .route("/api/admin/collection-sources/{id}", delete(admin_delete_collection_source))
        .route(
            "/api/admin/collection-tasks",
            get(admin_list_collection_tasks).post(admin_create_collection_task),
        )
        .route("/api/admin/collection-tasks/{id}/retry", post(admin_retry_collection_task))
        .route("/api/admin/collection-list", get(admin_collection_list))
        .route(
            "/api/admin/collection-switches",
            get(admin_get_collection_switches).post(admin_set_collection_switches),
        )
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
        .list_submission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default();
    let all_settings = st
        .engine
        .storage
        .list_group_settings()
        .await
        .unwrap_or_default();
    let reviews_by_chat: std::collections::HashMap<i64, SubmissionReview> = all_reviews
        .into_iter()
        .map(|r| (r.chat_id, r))
        .collect();
    let settings_by_chat: std::collections::HashMap<i64, GroupSettings> = all_settings
        .into_iter()
        .map(|g| (g.chat_id, g))
        .collect();
    for view in all_peers {
        let peer_id = view.peer.id;
        let source = reviews_by_chat
            .get(&peer_id)
            .map(|r| r.submitted_by)
            .filter(|uid| *uid > 0)
            .or_else(|| {
                settings_by_chat
                    .get(&peer_id)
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
                let hay = format!("{} {}", row.tg_user_id, row.channel).to_ascii_lowercase();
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
    audit(
        &st,
        if body.banned { "user.ban" } else { "user.unban" },
        &format!("user:{uid}"),
        json!({ "active": ban.active, "reason": reason }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "ban": ban })))
}

fn peer_lifecycle_status(peer: &TgPeer, review: Option<&SubmissionReview>) -> &'static str {
    if matches!(peer.status.as_str(), "dead" | "blacklisted") {
        return "down";
    }
    if let Some(r) = review {
        match r.status.as_str() {
            "rejected" => return "rejected",
            "approved" => return "active",
            "observing" => return "observing",
            "pending" => {
                return if peer.is_collected_tier() {
                    "pending"
                } else {
                    "pending_collect"
                };
            }
            _ => {}
        }
    }
    if peer.is_collected_tier() {
        "active"
    } else {
        "pending_collect"
    }
}

fn review_lifecycle_status(peer: Option<&TgPeer>, review: &SubmissionReview) -> &'static str {
    if let Some(p) = peer {
        if matches!(p.status.as_str(), "dead" | "blacklisted") {
            return "down";
        }
    }
    match review.status.as_str() {
        "rejected" => "rejected",
        "approved" => "active",
        "observing" => "observing",
        "pending" => {
            if peer.map(|p| p.is_collected_tier()).unwrap_or(false) {
                "pending"
            } else {
                "pending_collect"
            }
        }
        _ => "pending",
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
// Moderation: reports, takedown, peers, blacklist
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
struct ReportsQuery {
    status: Option<String>,
    channel: Option<String>,
    source: Option<String>,
    /// 类型：channel / group
    kind: Option<String>,
    /// 内容：video / photo / music / message / file
    content: Option<String>,
    category: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

async fn list_reports(
    State(st): State<AdminState>,
    Query(q): Query<ReportsQuery>,
) -> ApiResult {
    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty() && s != "all");
    let channel_filter = q
        .channel
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let source_filter = q
        .source
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .and_then(|v| v.trim_start_matches('@').parse::<i64>().ok());
    let type_filter = q
        .kind
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|v| !v.is_empty() && v != "all");
    let content_filter = q
        .content
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|v| !v.is_empty() && v != "all");
    let category_filter = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .map(str::to_string);
    let limit = q.limit.unwrap_or(200).min(500);
    let needle = q
        .q
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.trim_start_matches('@').to_lowercase());

    let reports = st.engine.storage.list_reports(None, 1000).await?;
    let hot_categories = st
        .engine
        .storage
        .list_hot_categories()
        .await
        .unwrap_or_default();
    let category_by_id: std::collections::HashMap<i64, HotCategory> =
        hot_categories.iter().cloned().map(|c| (c.id, c)).collect();
    let category_names: std::collections::HashMap<i64, String> =
        hot_categories.iter().map(|c| (c.id, c.name.clone())).collect();

    let all_peers = st
        .engine
        .storage
        .search_peers_admin(None, None, 2000, 0)
        .await
        .unwrap_or_default();
    let mut peer_by_id: std::collections::HashMap<i64, PeerAdminView> =
        std::collections::HashMap::new();
    let mut peer_by_username: std::collections::HashMap<String, PeerAdminView> =
        std::collections::HashMap::new();
    for view in all_peers {
        if let Some(username) = view.peer.username.as_ref() {
            peer_by_username.insert(username.to_ascii_lowercase(), view.clone());
        }
        peer_by_id.insert(view.peer.id, view);
    }
    let reviews = st
        .engine
        .storage
        .list_submission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default();
    let reviews_by_chat: std::collections::HashMap<i64, SubmissionReview> =
        reviews.into_iter().map(|r| (r.chat_id, r)).collect();
    let settings = st
        .engine
        .storage
        .list_group_settings()
        .await
        .unwrap_or_default();
    let settings_by_chat: std::collections::HashMap<i64, GroupSettings> =
        settings.into_iter().map(|g| (g.chat_id, g)).collect();

    let mut doc_cache: std::collections::HashMap<String, Option<IndexedDocument>> =
        std::collections::HashMap::new();
    let mut items: Vec<Value> = Vec::new();
    let mut channels_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut sources_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    for report in reports {
        let target = report.target.trim().to_string();
        let mut peer_view: Option<PeerAdminView> = None;
        let mut doc: Option<IndexedDocument> = None;

        if let Ok(id) = target.parse::<i64>() {
            peer_view = peer_by_id.get(&id).cloned();
        }
        if peer_view.is_none()
            && doc.is_none()
            && target.contains(':')
            && !target.contains("://")
        {
            let maybe_doc = if let Some(cached) = doc_cache.get(&target) {
                cached.clone()
            } else {
                let d = st.engine.storage.get_document(&target).await.ok().flatten();
                doc_cache.insert(target.clone(), d.clone());
                d
            };
            if let Some(d) = maybe_doc {
                peer_view = peer_by_id.get(&d.peer_id).cloned();
                doc = Some(d);
            }
        }
        if peer_view.is_none() && doc.is_none() {
            if let Some(parsed) = parse_takedown_target(&target) {
                match parsed {
                    TakedownTarget::PeerId(id) => {
                        peer_view = peer_by_id.get(&id).cloned();
                    }
                    TakedownTarget::Username(username) => {
                        peer_view = peer_by_username
                            .get(&username.to_ascii_lowercase())
                            .cloned();
                    }
                    TakedownTarget::Message {
                        username,
                        message_id,
                    } => {
                        if let Some(pv) = peer_by_username
                            .get(&username.to_ascii_lowercase())
                            .cloned()
                        {
                            let doc_id = format!("msg:{}:{}", pv.peer.id, message_id);
                            let maybe_doc = if let Some(cached) = doc_cache.get(&doc_id) {
                                cached.clone()
                            } else {
                                let d = st
                                    .engine
                                    .storage
                                    .get_document(&doc_id)
                                    .await
                                    .ok()
                                    .flatten();
                                doc_cache.insert(doc_id.clone(), d.clone());
                                d
                            };
                            peer_view = Some(pv);
                            doc = maybe_doc;
                        }
                    }
                }
            }
        }

        let peer_id = peer_view
            .as_ref()
            .map(|v| v.peer.id)
            .or_else(|| doc.as_ref().map(|d| d.peer_id));
        let review = peer_id.and_then(|id| reviews_by_chat.get(&id));
        let gs = peer_id.and_then(|id| settings_by_chat.get(&id));
        let channel = review
            .map(|r| {
                r.source_bot_username
                    .trim()
                    .trim_start_matches('@')
                    .to_string()
            })
            .filter(|s| !s.is_empty())
            .or_else(|| {
                report
                    .snapshot
                    .get("channel")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let submitted_by = review
            .map(|r| r.submitted_by)
            .filter(|uid| *uid > 0)
            .or_else(|| gs.map(|g| g.owner_tg_uid).filter(|uid| *uid > 0))
            .or_else(|| {
                report
                    .snapshot
                    .get("source")
                    .and_then(Value::as_i64)
                    .filter(|uid| *uid > 0)
            })
            .or_else(|| {
                if report.event_type == "report" {
                    report.reporter_uid.filter(|uid| *uid > 0)
                } else {
                    None
                }
            });
        if !channel.is_empty() {
            channels_set.insert(channel.clone());
        }
        if let Some(uid) = submitted_by {
            sources_set.insert(uid.to_string());
        }

        let peer_info = peer_view.as_ref().map(|v| &v.peer);
        let resource_kind = peer_info
            .map(|p| p.peer_type.clone())
            .or_else(|| {
                report
                    .snapshot
                    .get("resource_kind")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let resource_title = peer_info
            .map(|p| p.title.clone())
            .or_else(|| doc.as_ref().map(|d| d.peer_title.clone()))
            .or_else(|| {
                report
                    .snapshot
                    .get("resource_title")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let resource_username = peer_info
            .and_then(|p| p.username.clone())
            .or_else(|| doc.as_ref().and_then(|d| d.peer_username.clone()));
        let content_kind = doc
            .as_ref()
            .map(|d| match d.doc_kind {
                DocKind::Audio => "music".to_string(),
                DocKind::Post | DocKind::Article => "message".to_string(),
                other => other.as_str().to_string(),
            })
            .or_else(|| {
                report
                    .snapshot
                    .get("content_kind")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let content_title = doc
            .as_ref()
            .map(|d| {
                if d.title.is_empty() {
                    d.peer_title.clone()
                } else {
                    d.title.clone()
                }
            })
            .or_else(|| peer_info.map(|p| p.title.clone()))
            .or_else(|| {
                report
                    .snapshot
                    .get("content_title")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| report.target.clone());
        let content_url = doc
            .as_ref()
            .map(|d| d.url.clone())
            .or_else(|| {
                peer_info
                    .and_then(|p| p.username.as_ref())
                    .map(|u| format!("https://t.me/{u}"))
            })
            .or_else(|| {
                report
                    .snapshot
                    .get("content_url")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| report.target.clone());

        let is_nsfw = peer_info.map(|p| p.is_nsfw).unwrap_or(false)
            || doc.as_ref().map(|d| d.is_nsfw).unwrap_or(false);
        let peer_category = peer_view.as_ref().and_then(|v| v.hot_category_id);
        let mut categories: Vec<Value> = Vec::new();
        if let Some(cat) = peer_category.and_then(|id| category_by_id.get(&id)) {
            categories.push(json!({
                "id": cat.id,
                "name": cat.name,
                "emoji": cat.emoji,
            }));
        }
        if is_nsfw
            && !categories
                .iter()
                .any(|c| c.get("name").and_then(Value::as_str) == Some("成人内容"))
        {
            categories.push(json!({
                "id": Value::Null,
                "name": "成人内容",
                "emoji": "🔞",
            }));
        }

        if let Some(stf) = status_filter.as_deref() {
            if report.status != stf {
                continue;
            }
        }
        if let Some(ch) = channel_filter.as_deref() {
            if channel.to_ascii_lowercase() != ch {
                continue;
            }
        }
        if let Some(uid) = source_filter {
            if submitted_by != Some(uid) {
                continue;
            }
        }
        if let Some(tf) = type_filter.as_deref() {
            if resource_kind != tf {
                continue;
            }
        }
        if let Some(cf) = content_filter.as_deref() {
            if content_kind != cf {
                continue;
            }
        }
        if let Some(cat) = category_filter.as_deref() {
            let ok = if cat == "none" {
                peer_category.is_none() && !is_nsfw
            } else {
                let selected_id = cat.parse::<i64>().ok();
                let selected_name = selected_id
                    .and_then(|id| category_names.get(&id))
                    .map(String::as_str);
                peer_category == selected_id
                    || (is_nsfw && selected_name == Some("成人内容"))
            };
            if !ok {
                continue;
            }
        }
        if let Some(nd) = needle.as_deref() {
            let hay = format!(
                "{} {} {} {} {} {} {} {} {}",
                channel,
                submitted_by.map(|u| u.to_string()).unwrap_or_default(),
                resource_kind,
                resource_title,
                resource_username.clone().unwrap_or_default(),
                content_kind,
                content_title,
                content_url,
                report.reason.to_lowercase(),
            )
            .to_ascii_lowercase();
            if !hay.contains(nd) {
                continue;
            }
        }

        items.push(json!({
            "id": report.id,
            "event_type": report.event_type,
            "reporter_uid": report.reporter_uid,
            "target": report.target,
            "reason": report.reason,
            "status": report.status,
            "resolution": report.resolution,
            "created_at": report.created_at,
            "resolved_at": report.resolved_at,
            "snapshot": report.snapshot,
            "channel": channel,
            "submitted_by": submitted_by,
            "resource_id": peer_id,
            "resource_kind": resource_kind,
            "resource_title": resource_title,
            "resource_username": resource_username,
            "content_kind": content_kind,
            "content_title": content_title,
            "content_url": content_url,
            "categories": categories,
        }));
    }

    items.truncate(limit);
    Ok(Json(json!({
        "items": items,
        "channels": channels_set.into_iter().collect::<Vec<_>>(),
        "sources": sources_set.into_iter().collect::<Vec<_>>(),
        "categories": hot_categories
            .iter()
            .map(|c| json!({ "id": c.id, "name": c.name, "emoji": c.emoji }))
            .collect::<Vec<_>>(),
    })))
}

/// What a takedown target string points at.
#[derive(Debug, PartialEq)]
pub enum TakedownTarget {
    PeerId(i64),
    Username(String),
    /// A single message: `t.me/<username>/<message_id>`.
    Message { username: String, message_id: i64 },
}

/// Parses `-100123`, `@name`, `name`, `https://t.me/name`, `t.me/s/name`, `t.me/name/42`.
pub fn parse_takedown_target(raw: &str) -> Option<TakedownTarget> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(id) = t.parse::<i64>() {
        return Some(TakedownTarget::PeerId(id));
    }
    let path = t
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    let path = path
        .strip_prefix("t.me/")
        .or_else(|| path.strip_prefix("telegram.me/"))
        .unwrap_or(path);
    let path = path.strip_prefix("s/").unwrap_or(path);
    let path = path.trim_start_matches('@').trim_end_matches('/');
    let mut parts = path.split('/');
    let name = parts.next()?.split('?').next()?;
    let valid_name = name.len() >= 4
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid_name {
        return None;
    }
    match parts.next().and_then(|m| m.split('?').next()?.parse::<i64>().ok()) {
        Some(message_id) => Some(TakedownTarget::Message {
            username: name.to_string(),
            message_id,
        }),
        None => Some(TakedownTarget::Username(name.to_string())),
    }
}

#[derive(Deserialize)]
struct TakedownReq {
    #[serde(default)]
    target: String,
    #[serde(default)]
    doc_ids: Vec<String>,
    reason: String,
    /// Also add a blacklist rule so the peer stays out of crawl and search. Default true.
    blacklist: Option<bool>,
}

/// Executes a takedown and returns a JSON summary. Shared by `/takedown` and report resolution.
async fn execute_takedown(
    st: &AdminState,
    target: &str,
    doc_ids: &[String],
    reason: &str,
    blacklist: bool,
) -> std::result::Result<Value, ApiError> {
    let engine = &st.engine;
    if !doc_ids.is_empty() {
        let removed = engine.takedown_documents(doc_ids).await?;
        return Ok(json!({ "scope": "documents", "removed_documents": removed }));
    }
    let parsed = parse_takedown_target(target)
        .ok_or_else(|| ApiError::bad_request(format!("unrecognised takedown target: {target}")))?;
    match parsed {
        TakedownTarget::PeerId(peer_id) => {
            let removed = engine.takedown_peer(peer_id, reason, blacklist).await?;
            Ok(json!({ "scope": "peer", "peer_id": peer_id, "removed_documents": removed }))
        }
        TakedownTarget::Username(username) => {
            match engine.storage.find_peer_by_username(&username).await? {
                Some(peer) => {
                    let removed = engine.takedown_peer(peer.id, reason, blacklist).await?;
                    if blacklist {
                        engine.storage.add_blacklist_rule("username", &username, reason).await?;
                    }
                    Ok(json!({ "scope": "peer", "peer_id": peer.id, "username": username, "removed_documents": removed }))
                }
                None if blacklist => {
                    // Not indexed (yet): pre-emptively block it from ever being served.
                    engine.storage.add_blacklist_rule("username", &username, reason).await?;
                    Ok(json!({ "scope": "username_rule", "username": username, "removed_documents": 0 }))
                }
                None => Err(ApiError::not_found(format!("no indexed peer @{username}"))),
            }
        }
        TakedownTarget::Message { username, message_id } => {
            let peer = engine
                .storage
                .find_peer_by_username(&username)
                .await?
                .ok_or_else(|| ApiError::not_found(format!("no indexed peer @{username}")))?;
            let doc_id = format!("msg:{}:{}", peer.id, message_id);
            let removed = engine.takedown_documents(std::slice::from_ref(&doc_id)).await?;
            Ok(json!({ "scope": "message", "doc_id": doc_id, "removed_documents": removed }))
        }
    }
}

async fn takedown(State(st): State<AdminState>, Json(body): Json<TakedownReq>) -> ApiResult {
    let reason = body.reason.trim();
    if reason.is_empty() {
        return Err(ApiError::bad_request("reason is required"));
    }
    let doc_ids: Vec<String> = body
        .doc_ids
        .iter()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .collect();
    let summary = execute_takedown(&st, &body.target, &doc_ids, reason, body.blacklist.unwrap_or(true)).await?;
    audit(&st, "content.takedown", body.target.trim(), json!({ "reason": reason, "result": summary })).await;
    Ok(Json(summary))
}

#[derive(Deserialize)]
struct ResolveReportReq {
    /// "dismiss" | "takedown" | "warn"
    action: String,
    #[serde(default)]
    note: String,
    blacklist: Option<bool>,
}

async fn resolve_report(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<ResolveReportReq>,
) -> ApiResult {
    let note = body.note.trim();
    let (status, takedown, default_resolution) = match body.action.as_str() {
        "dismiss" => ("dismissed", None, ""),
        "warn" => ("warned", None, "已警告"),
        "takedown" => {
            let report = st
                .engine
                .storage
                .get_report(id)
                .await?
                .ok_or_else(|| ApiError::not_found(format!("report #{id}")))?;
            let reason = if note.is_empty() {
                format!("report #{id}: {}", report.reason)
            } else {
                format!("report #{id}: {note}")
            };
            let summary =
                execute_takedown(&st, &report.target, &[], &reason, body.blacklist.unwrap_or(true)).await?;
            ("resolved", Some(summary), "")
        }
        other => return Err(ApiError::bad_request(format!("unknown action: {other}"))),
    };
    let resolution = match &takedown {
        Some(summary) => format!("takedown: {summary}{}", if note.is_empty() { String::new() } else { format!(" — {note}") }),
        None => {
            if note.is_empty() {
                default_resolution.to_string()
            } else {
                note.to_string()
            }
        }
    };
    let report = st
        .engine
        .storage
        .resolve_report(id, status, &resolution)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("report #{id}")))?;
    audit(&st, "report.resolve", &format!("report:{id}"), json!({ "status": status, "note": note, "takedown": takedown })).await;
    Ok(Json(json!({ "report": report, "takedown": takedown })))
}

#[derive(Deserialize)]
struct PeerParams {
    q: Option<String>,
    status: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

async fn list_peers(State(st): State<AdminState>, Query(p): Query<PeerParams>) -> ApiResult {
    let peers = st
        .engine
        .storage
        .search_peers_admin(
            p.q.as_deref(),
            status_filter(&p.status),
            clamp_limit(p.limit, 50, 200),
            p.offset.unwrap_or(0),
        )
        .await?;
    Ok(Json(json!(peers)))
}

#[derive(Deserialize)]
struct ReviewPeerReq {
    approve: bool,
    #[serde(default)]
    note: String,
}

/// Human decision on a channel held by curation (or any indexed peer). Approval makes it
/// searchable and recrawls it so its links are followed; rejection takes it down.
async fn review_peer(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<ReviewPeerReq>,
) -> ApiResult {
    let note = body.note.trim().to_string();
    if !body.approve && note.is_empty() {
        return Err(ApiError::bad_request("a rejection needs a reason"));
    }
    let peer = st
        .engine
        .storage
        .get_peer(id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("peer {id}")))?;
    st.engine
        .storage
        .record_peer_review(&PeerReview {
            peer_id: id,
            verdict: if body.approve { "accept" } else { "reject" }.into(),
            reason_code: if body.approve { String::new() } else { "admin".into() },
            source: "admin".into(),
            note: note.clone(),
            reviewed_at: chrono::Utc::now(),
        })
        .await?;
    let removed = if body.approve {
        st.engine.storage.set_peer_status(id, "active").await?;
        // Paused crawler: the refresh loop picks the channel up once crawling is back on.
        if let Some(username) = peer.username.clone().filter(|_| st.config.crawler_enabled) {
            let crawler = st.crawler.clone();
            tokio::spawn(async move {
                if let Err(e) = crawler.process_target(&format!("@{username}")).await {
                    tracing::warn!("recrawl after approval of @{username} failed: {e}");
                }
            });
        }
        0
    } else {
        st.engine.takedown_peer(id, &format!("admin: {note}"), true).await?
    };
    audit(
        &st,
        if body.approve { "peer.approve" } else { "peer.reject" },
        &format!("peer:{id}"),
        json!({ "title": peer.title, "username": peer.username, "note": note }),
    )
    .await;
    Ok(Json(json!({ "approved": body.approve, "removed_documents": removed })))
}

// ----------------------------------------------------------------------------
// Prohibited keywords (editable lists behind the safety sentinel and curation)
// ----------------------------------------------------------------------------

fn keywords_payload() -> Value {
    let k = keywords::current();
    json!({
        "categories": keywords::CATEGORIES.iter().map(|c| json!({
            "id": c.id,
            "label": c.label,
            "description": c.description,
            "locked": c.locked,
            "terms": k.get(c.id).cloned().unwrap_or_default(),
        })).collect::<Vec<_>>(),
    })
}

async fn list_keywords() -> ApiResult {
    Ok(Json(keywords_payload()))
}

/// Persists `next`, swaps it in, and audits the diff for one category.
async fn save_keywords(st: &AdminState, id: &str, before: &[String], next: keywords::KeywordSets, action: &str) -> ApiResult {
    let value = serde_json::to_value(&next).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    st.engine.storage.put_setting(keywords::SETTINGS_KEY, &value).await?;
    let after = next.get(id).cloned().unwrap_or_default();
    keywords::replace(next);
    let added: Vec<&String> = after.iter().filter(|t| !before.contains(t)).collect();
    let removed: Vec<&String> = before.iter().filter(|t| !after.contains(t)).collect();
    audit(st, action, &format!("keywords:{id}"), json!({ "added": added, "removed": removed })).await;
    Ok(Json(keywords_payload()))
}

#[derive(Deserialize)]
struct UpdateKeywordsReq {
    terms: Vec<String>,
}

async fn update_keywords(
    State(st): State<AdminState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateKeywordsReq>,
) -> ApiResult {
    let current = keywords::current();
    let before = current.get(&id).cloned().ok_or_else(|| ApiError::not_found(format!("keyword list {id}")))?;
    let mut next = (*current).clone();
    next.set_category(&id, &body.terms).map_err(ApiError::bad_request)?;
    save_keywords(&st, &id, &before, next, "keywords.update").await
}

async fn reset_keywords(State(st): State<AdminState>, Path(id): Path<String>) -> ApiResult {
    let current = keywords::current();
    let before = current.get(&id).cloned().ok_or_else(|| ApiError::not_found(format!("keyword list {id}")))?;
    let defaults = keywords::KeywordSets::default();
    let mut next = (*current).clone();
    next.set_category(&id, defaults.get(&id).expect("known list")).map_err(ApiError::bad_request)?;
    save_keywords(&st, &id, &before, next, "keywords.reset").await
}

#[derive(Deserialize)]
struct TestKeywordsReq {
    text: String,
}

/// Shows which rules a piece of text would trigger, for tuning the lists.
async fn test_keywords(Json(body): Json<TestKeywordsReq>) -> ApiResult {
    use sousou_crawler::curation::{self, LanguageScope, PeerSample, Verdict};
    let text = body.text.chars().take(4000).collect::<String>();
    let as_block = |r: sousou_core::Result<()>| match r {
        Ok(()) => json!({ "blocked": false }),
        Err(e) => json!({ "blocked": true, "reason": e.to_string() }),
    };
    let sample = PeerSample { title: text.clone(), ..Default::default() };
    let verdict = match curation::rule_verdict(&sample, LanguageScope::Any) {
        Verdict::Accept => json!({ "decision": "accept" }),
        Verdict::Reject(reason, note) => json!({ "decision": "reject", "reason": reason.code(), "note": note }),
        Verdict::Review(note) => json!({ "decision": "review", "note": note }),
    };
    Ok(Json(json!({
        "content": as_block(SafetySentinel::check_text(&text)),
        "query": as_block(SafetySentinel::check_query(&text)),
        "age_review": SafetySentinel::needs_age_review(&text),
        "gambling_score": curation::gambling_score(&text),
        "fraud_hits": curation::fraud_hits(&text),
        "channel_verdict": verdict,
    })))
}

static REREVIEW_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static VECTOR_REBUILD_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Deserialize)]
struct SeedImportReq {
    text: String,
    /// Where the list came from ("tgstat", "seed" ...); shown in the crawl queue.
    #[serde(default)]
    source: Option<String>,
}

/// Bulk-queues public usernames found in pasted text (a TGStat ranking page, a list of
/// links). Seeds are ordinary discoveries: the size gate, curation and expansion rules all
/// apply, unlike a single admin "crawl this" which is trusted.
async fn import_seeds(State(st): State<AdminState>, Json(req): Json<SeedImportReq>) -> ApiResult {
    let source = req
        .source
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s.len() <= 20 && s.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        .filter(|s| !matches!(s.as_str(), "admin" | "user_submit"))
        .unwrap_or_else(|| "seed".to_string());
    let names = sousou_crawler::extract_seed_usernames(&req.text);
    if names.len() > 2000 {
        return Err(ApiError::bad_request("at most 2000 usernames per import"));
    }
    let mut queued = 0usize;
    for name in &names {
        let task = sousou_crawler::SnowballTarget::PublicUsername(name.clone()).to_crawl_task(&source, 60, None);
        if st.engine.storage.enqueue_crawl_task(task).await? {
            queued += 1;
        }
    }
    let detail = json!({ "source": source, "found": names.len(), "queued": queued, "already_known": names.len() - queued });
    audit(&st, "crawler.seed_import", &source, detail.clone()).await;
    Ok(Json(detail))
}

/// Re-embeds the whole index in the background (after switching the embedding model).
async fn start_vector_rebuild(State(st): State<AdminState>) -> ApiResult {
    use std::sync::atomic::Ordering;
    if VECTOR_REBUILD_RUNNING.swap(true, Ordering::SeqCst) {
        return Err(ApiError::new(StatusCode::CONFLICT, "a vector rebuild is already running"));
    }
    audit(&st, "vectors.rebuild.start", "all_documents", json!({})).await;
    let st2 = st.clone();
    tokio::spawn(async move {
        let started = std::time::Instant::now();
        let result = st2.engine.rebuild_vectors().await;
        VECTOR_REBUILD_RUNNING.store(false, Ordering::SeqCst);
        let detail = match result {
            Ok(n) => json!({ "vectors": n, "seconds": started.elapsed().as_secs() }),
            Err(e) => json!({ "error": e.to_string() }),
        };
        audit(&st2, "vectors.rebuild.done", "all_documents", detail).await;
    });
    Ok(Json(json!({ "started": true })))
}

#[derive(Deserialize, Default)]
struct RereviewReq {
    /// Ask the AI reviewer again even for peers it accepted before.
    #[serde(default)]
    fresh_ai: bool,
}

/// Starts a background curation pass over every indexed peer (one at a time).
async fn start_rereview(State(st): State<AdminState>, body: axum::body::Bytes) -> ApiResult {
    // The body is optional; an empty one (with or without a JSON content type) means defaults.
    let req: RereviewReq = if body.iter().all(u8::is_ascii_whitespace) {
        RereviewReq::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::bad_request(format!("invalid body: {e}")))?
    };
    let fresh_ai = req.fresh_ai;
    use std::sync::atomic::Ordering;
    if REREVIEW_RUNNING.swap(true, Ordering::SeqCst) {
        return Err(ApiError::new(StatusCode::CONFLICT, "a curation pass is already running"));
    }
    audit(&st, "curation.rereview.start", "all_peers", json!({ "fresh_ai": fresh_ai })).await;
    let st2 = st.clone();
    tokio::spawn(async move {
        let result = st2.crawler.rereview_all(fresh_ai).await;
        REREVIEW_RUNNING.store(false, Ordering::SeqCst);
        let detail = match result {
            Ok(summary) => json!(summary),
            Err(e) => json!({ "error": e.to_string() }),
        };
        audit(&st2, "curation.rereview.done", "all_peers", detail).await;
    });
    Ok(Json(json!({ "started": true })))
}

async fn remove_blacklist_rule(State(st): State<AdminState>, Path(id): Path<i64>) -> ApiResult {
    if !st.engine.storage.remove_blacklist_rule(id).await? {
        return Err(ApiError::not_found(format!("blacklist rule #{id}")));
    }
    audit(&st, "blacklist.remove", &format!("rule:{id}"), json!({})).await;
    Ok(Json(json!({ "removed": true })))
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


// ----------------------------------------------------------------------------
// Discovery links (P3): link-only candidates; harvesting is a separate switch
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
struct DiscoveryLinksQuery {
    state: Option<String>,
    limit: Option<usize>,
}

async fn list_discovery_links_admin(
    State(st): State<AdminState>,
    Query(q): Query<DiscoveryLinksQuery>,
) -> ApiResult {
    let state = q.state.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let limit = q.limit.unwrap_or(100).min(500);
    let links = st.engine.storage.list_discovery_links(state, limit).await?;
    Ok(Json(json!({ "links": links })))
}

#[derive(Deserialize)]
struct DiscoveryLinkReq {
    keyword: String,
    #[serde(default)]
    source: String,
    username: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    member_count: i32,
    #[serde(default)]
    kind: String,
}

#[derive(Deserialize)]
struct DiscoveryLinksReq {
    links: Vec<DiscoveryLinkReq>,
}

async fn record_discovery_links_admin(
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
            source: if l.source.trim().is_empty() {
                "manual".to_string()
            } else {
                l.source.trim().to_string()
            },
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

async fn harvest_discovery_links_admin(State(st): State<AdminState>) -> ApiResult {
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
// ---------------------------------------------------------------------------
// 榜单管理（后台）：四个榜单的人工条目 / 排序 / 删除（算法后置写 score）
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct RankingEntriesQuery {
    pub key: String,
    #[serde(default)]
    pub q: Option<String>,
}

async fn resolve_ranking_entry_peer(st: &AdminState, target: &str) -> Option<TgPeer> {
    if let Some(parsed) = parse_takedown_target(target) {
        let found = match parsed {
            TakedownTarget::PeerId(id) => st.engine.storage.get_peer(id).await.ok().flatten(),
            TakedownTarget::Username(u) => st.engine.storage.find_peer_by_username(&u).await.ok().flatten(),
            TakedownTarget::Message { username, .. } => {
                st.engine.storage.find_peer_by_username(&username).await.ok().flatten()
            }
        };
        if found.is_some() {
            return found;
        }
    }
    let name = target.trim().trim_start_matches('@');
    if !name.is_empty() {
        return st.engine.storage.find_peer_by_username(name).await.ok().flatten();
    }
    None
}

fn ranking_weights_from_value(v: &Value) -> rank_algo::BoardWeights {
    let channel = v.get("channel").cloned().unwrap_or(Value::Null);
    let group = v.get("group").cloned().unwrap_or(Value::Null);
    let video = v.get("video").cloned().unwrap_or(Value::Null);
    let newcomer = v.get("newcomer").cloned().unwrap_or(Value::Null);
    rank_algo::BoardWeights {
        channel: rank_algo::ChannelBoardWeights {
            quality: weight(&channel, "quality", 0.60),
            freshness: weight(&channel, "freshness", 0.40),
            tgcred_share: weight(&channel, "tgcred_share", 0.20),
            freshness_half_life_hours: weight(&channel, "freshness_half_life_hours", 72.0),
        },
        group: rank_algo::GroupBoardWeights {
            online: weight(&group, "online", 0.50),
            activity: weight(&group, "activity", 0.35),
            freshness: weight(&group, "freshness", 0.15),
            freshness_half_life_hours: weight(&group, "freshness_half_life_hours", 168.0),
        },
        video: rank_algo::VideoBoardWeights {
            quality: weight(&video, "quality", 0.60),
            engagement: weight(&video, "engagement", 0.40),
        },
        newcomer: rank_algo::NewcomerBoardWeights {
            recency: weight(&newcomer, "recency", 0.40),
            quality: weight(&newcomer, "quality", 0.60),
            tgcred_share: weight(&newcomer, "tgcred_share", 0.30),
            window_days: weight(&newcomer, "window_days", 30.0),
        },
        thresholds: rank_algo::BoardThresholds {
            group_min_members: threshold(v, "group_min_members", 50),
            channel_min_members: threshold(v, "channel_min_members", 100),
            newcomer_min_members: threshold(v, "newcomer_min_members", 50),
        },
    }
}

pub async fn admin_list_ranking_entries(
    State(st): State<AdminState>,
    Query(q): Query<RankingEntriesQuery>,
) -> ApiResult {
    let key = q.key.trim();
    if key.is_empty() {
        return Err(ApiError::bad_request("key is required"));
    }
    let defs = st.engine.storage.list_ranking_defs().await.unwrap_or_default();
    let def = defs.iter().find(|d| d.key == key).cloned();
    let needle = q
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    let mut entries = st.engine.storage.list_ranking_entries(key).await?;
    // 已下架的条目（hidden）不回到后台列表。
    entries.retain(|e| !e.hidden);
    let reviews = st
        .engine
        .storage
        .list_submission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default();
    let reviews_by_chat: HashMap<i64, SubmissionReview> =
        reviews.into_iter().map(|r| (r.chat_id, r)).collect();
    if let Some(n) = &needle {
        entries.retain(|e| e.title.to_lowercase().contains(n) || e.target.to_lowercase().contains(n));
    }
    let now = Utc::now();
    let weights_json = load_algorithm_weights(&st).await;
    let weights = ranking_weights_from_value(&weights_json);
    let stats = st.engine.storage.peer_content_stats().await.unwrap_or_default();

    struct ResolvedEntry {
        entry: RankingEntry,
        doc: Option<IndexedDocument>,
        peer: Option<TgPeer>,
    }
    let mut resolved: Vec<ResolvedEntry> = Vec::with_capacity(entries.len());
    for e in entries {
        let mut doc: Option<IndexedDocument> = None;
        let mut peer: Option<TgPeer> = None;
        if key == "video" {
            // 算法视频条目以视频文档 doc_id 为 target；人工视频条目仍按 peer 目标兼容解析。
            if let Ok(Some(d)) = st.engine.storage.get_document(&e.target).await {
                if let Ok(Some(p)) = st.engine.storage.get_peer(d.peer_id).await {
                    peer = Some(p);
                } else if let Some(u) = d.peer_username.as_deref() {
                    peer = st.engine.storage.find_peer_by_username(u).await.ok().flatten();
                }
                doc = Some(d);
            }
        }
        if peer.is_none() {
            peer = resolve_ranking_entry_peer(&st, &e.target).await;
        }
        resolved.push(ResolvedEntry { entry: e, doc, peer });
    }
    let peer_ids: Vec<i64> = resolved.iter().filter_map(|r| r.peer.as_ref().map(|p| p.id)).collect();
    let window = if peer_ids.is_empty() {
        HashMap::new()
    } else {
        st.engine.storage.peer_window_stats(&peer_ids, 3).await.unwrap_or_default()
    };
    let peer_categories = if peer_ids.is_empty() {
        HashMap::new()
    } else {
        st.engine.storage.peer_hot_categories(&peer_ids).await.unwrap_or_default()
    };
    let hot_categories = st.engine.storage.list_hot_categories().await.unwrap_or_default();
    let category_by_id: HashMap<i64, HotCategory> =
        hot_categories.into_iter().map(|c| (c.id, c)).collect();
    let mut enriched: Vec<Value> = Vec::with_capacity(resolved.len());
    for r in resolved {
        let ResolvedEntry { entry: e, doc, peer } = r;
        let settings = match &peer {
            Some(p) => st.engine.storage.get_group_settings(p.id).await.ok().flatten(),
            None => None,
        };
        let channel = peer
            .as_ref()
            .and_then(|p| reviews_by_chat.get(&p.id))
            .map(|r| r.source_bot_username.trim().trim_start_matches('@').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        let capabilities = submission_capabilities(settings.as_ref());
        let doc_count = peer
            .as_ref()
            .and_then(|p| stats.get(&p.id))
            .map(|s| s.posts)
            .unwrap_or(0);
        // 收益功能：当前从机器人能力字典中临时筛选变现相关项（TD-001 待统一能力字典）。
        let revenue_features: Vec<Value> = capabilities
            .iter()
            .filter(|c| {
                matches!(
                    c.get("key").and_then(Value::as_str),
                    Some("self_promo" | "timed_ads" | "ad_top" | "cross_promo" | "boost")
                )
            })
            .cloned()
            .collect();
        let resource_type = match (&peer, &doc) {
            (_, Some(_)) => "video",
            (Some(p), None) if p.peer_type == "channel" => "channel",
            (Some(_), None) => "group",
            (None, None) if e.kind == "channel" || e.kind == "group" => e.kind.as_str(),
            (None, None) if key == "channel" => "channel",
            _ => "group",
        };
        let metric_input: Option<(&str, f64)> = match key {
            "channel" => peer.as_ref().map(|p| {
                let ev = rank_algo::evaluate_channel(p, stats.get(&p.id), now, &weights);
                ("质量", ev.score)
            }),
            "group" => peer.as_ref().map(|p| {
                let daily = window.get(&p.id).map(|w| w.posts as f64 / 3.0);
                let ev = rank_algo::evaluate_group(p, stats.get(&p.id), daily, now, &weights);
                ("活跃", ev.score)
            }),
            "video" => match (&doc, &peer) {
                (Some(d), Some(p)) => {
                    let src_q = Some(clamp01(sousou_algo::content_quality(p, stats.get(&p.id), now)));
                    let ev = rank_algo::evaluate_video(d, Some(p), src_q, &weights);
                    Some(("质量", ev.score))
                }
                (None, Some(p)) => Some((
                    "质量",
                    score_for_submission("video", Some(p), p.member_count.max(1), &weights_json),
                )),
                _ => None,
            },
            "newcomer" => peer.as_ref().map(|p| {
                let label = if resource_type == "channel" { "质量" } else { "活跃" };
                let ev = rank_algo::evaluate_newcomer(p, stats.get(&p.id), now, &weights);
                (label, ev.score)
            }),
            _ => None,
        };
        // 资源等级 = 生命周期档位（D/E 已收录；F/G 线索），不再是 A-E 质量评级；视频不评级。
        let metric = metric_input.map(|(label, value)| {
            let mut obj = json!({ "label": label, "value": value });
            if key != "video" {
                if let Some(p) = &peer {
                    obj["grade"] = json!(p.tier);
                }
            }
            obj
        });
        let beneficiary_uid = settings.as_ref().map(|g| g.owner_tg_uid).filter(|uid| *uid > 0);
        let is_nsfw = match (&doc, &peer) {
            (Some(d), _) => d.is_nsfw,
            (None, Some(p)) => p.is_nsfw,
            _ => false,
        };
        let title = if e.title.trim().is_empty() {
            doc.as_ref()
                .map(|d| d.title.clone())
                .filter(|t| !t.trim().is_empty())
                .or_else(|| peer.as_ref().map(|p| p.title.clone()))
                .unwrap_or_else(|| e.target.clone())
        } else {
            e.title.clone()
        };
        let review = peer.as_ref().and_then(|p| reviews_by_chat.get(&p.id));
        let lifecycle_status = content_lifecycle_status(peer.as_ref(), review);
        let mut categories: Vec<Value> = Vec::new();
        let peer_category = peer
            .as_ref()
            .and_then(|p| peer_categories.get(&p.id).and_then(|v| *v));
        if let Some(cat) = peer_category.and_then(|id| category_by_id.get(&id)) {
            categories.push(json!({
                "id": cat.id,
                "name": cat.name,
                "emoji": cat.emoji,
            }));
        }
        if is_nsfw
            && !categories
                .iter()
                .any(|c| c.get("name").and_then(Value::as_str) == Some("成人内容"))
        {
            categories.push(json!({
                "id": Value::Null,
                "name": "成人内容",
                "emoji": "🔞",
            }));
        }
        enriched.push(json!({
            "id": e.id,
            "def_key": e.def_key,
            "target": e.target,
            "title": title,
            "kind": e.kind,
            "sort": e.sort,
            "pinned": e.pinned,
            "hidden": e.hidden,
            "score": e.score,
            "meta": e.meta,
            "resource_type": resource_type,
            "peer": peer.as_ref().map(|p| json!({
                "id": p.id,
                "title": p.title,
                "username": p.username,
                "peer_type": p.peer_type,
                "member_count": p.member_count,
                "online_count": p.online_count,
                "quality_score": p.quality_score,
                "active_posters_ratio": p.active_posters_ratio,
                "avg_views": p.avg_views,
                "is_nsfw": p.is_nsfw,
            })),
            "is_nsfw": is_nsfw,
            "tier": peer.as_ref().map(|p| p.tier.clone()),
            "tier_since": peer.as_ref().and_then(|p| p.tier_since.map(|t| t.to_rfc3339())),
            "source_peer": if key == "video" {
                peer.as_ref().map(|p| json!({
                    "id": p.id,
                    "title": p.title,
                    "username": p.username,
                }))
            } else {
                None
            },
            "doc": doc.as_ref().map(|d| json!({
                "doc_id": d.doc_id,
                "url": d.url,
                "views": d.views,
                "forwards": d.forwards,
                "replies": d.replies,
                "clicks": d.clicks,
            })),
            "channel": channel,
            "doc_count": doc_count,
            "lifecycle_status": lifecycle_status,
            "categories": categories,
            "bot_is_admin": settings.as_ref().map(|g| g.bot_is_admin),
            "capabilities": capabilities,
            "revenue_features": revenue_features,
            "beneficiary_uid": beneficiary_uid,
            "metric": metric,
        }));
    }
    Ok(Json(json!({ "key": key, "def": def, "entries": enriched })))
}
#[derive(Deserialize)]
pub struct RankingEntryReq {
    pub def_key: String,
    pub target: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub sort: Option<i32>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub hidden: Option<bool>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub meta: Option<serde_json::Value>,
}

pub async fn admin_upsert_ranking_entry(
    State(st): State<AdminState>,
    Json(body): Json<RankingEntryReq>,
) -> ApiResult {
    let def_key = body.def_key.trim();
    let target = body.target.trim();
    if def_key.is_empty() || target.is_empty() {
        return Err(ApiError::bad_request("def_key and target are required"));
    }
    let defs = st.engine.storage.list_ranking_defs().await.unwrap_or_default();
    if !defs.iter().any(|d| d.key == def_key) {
        return Err(ApiError::bad_request(format!("unknown ranking: {def_key}")));
    }
    let existing = st.engine.storage.list_ranking_entries(def_key).await.unwrap_or_default();
    let current = existing.iter().find(|e| e.target == target);
    let sort = body.sort.unwrap_or_else(|| {
        current
            .map(|e| e.sort)
            .filter(|s| *s > 0)
            .unwrap_or_else(|| existing.iter().map(|e| e.sort).max().unwrap_or(0) + 10)
    });
    // 后台未提交的字段（pinned / hidden / score / meta / kind）保留数据库当前值，避免编辑时被清空。
    let kind = body
        .kind
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .or_else(|| current.map(|e| e.kind.clone()))
        .unwrap_or_else(|| "channel".to_string());
    let title = body
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| current.map(|e| e.title.clone()))
        .unwrap_or_else(|| target.to_string());
    let saved = st
        .engine
        .storage
        .upsert_ranking_entry(&sousou_core::RankingEntry {
            id: 0,
            def_key: def_key.to_string(),
            target: target.to_string(),
            title,
            kind,
            sort,
            pinned: body.pinned.unwrap_or_else(|| current.map(|e| e.pinned).unwrap_or(false)),
            hidden: body.hidden.unwrap_or(false),
            score: body.score.unwrap_or_else(|| current.map(|e| e.score).unwrap_or(0.0)),
            meta: body
                .meta
                .unwrap_or_else(|| current.map(|e| e.meta.clone()).unwrap_or_else(|| json!({}))),
        })
        .await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("ranking_entry.upsert", &format!("{def_key}:{target}"), &json!({ "id": saved.id }))
        .await;
    Ok(Json(json!({ "ok": true, "entry": saved })))
}

#[derive(Deserialize)]
pub struct ReorderRankingEntriesReq {
    pub def_key: String,
    pub ids: Vec<i64>,
}

pub async fn admin_reorder_ranking_entries(
    State(st): State<AdminState>,
    Json(body): Json<ReorderRankingEntriesReq>,
) -> ApiResult {
    let def_key = body.def_key.trim();
    if def_key.is_empty() {
        return Err(ApiError::bad_request("def_key is required"));
    }
    let updated = st.engine.storage.reorder_ranking_entries(def_key, &body.ids).await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("ranking_entry.reorder", def_key, &json!({ "count": updated }))
        .await;
    Ok(Json(json!({ "ok": true, "updated": updated })))
}

pub async fn admin_delete_ranking_entry(
    State(st): State<AdminState>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> ApiResult {
    // 找到条目，算法条目「下架」写 hidden=true 以在后续重算后仍保持下架；人工条目直接删除。
    let defs = st.engine.storage.list_ranking_defs().await.unwrap_or_default();
    let mut found: Option<RankingEntry> = None;
    for d in &defs {
        if let Ok(rows) = st.engine.storage.list_ranking_entries(&d.key).await {
            if let Some(e) = rows.into_iter().find(|e| e.id == id) {
                found = Some(e);
                break;
            }
        }
    }
    let Some(entry) = found else {
        return Err(ApiError::not_found(format!("ranking entry {id}")));
    };
    let source = entry
        .meta
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("manual");
    if source == "algorithm" {
        let mut meta = entry.meta.clone();
        if let Some(obj) = meta.as_object_mut() {
            obj.insert("dismissed".to_string(), json!(true));
            obj.insert("dismissed_at".to_string(), json!(Utc::now().to_rfc3339()));
        }
        st.engine
            .storage
            .upsert_ranking_entry(&RankingEntry {
                id: 0,
                def_key: entry.def_key.clone(),
                target: entry.target.clone(),
                title: entry.title.clone(),
                kind: entry.kind.clone(),
                sort: entry.sort,
                pinned: entry.pinned,
                hidden: true,
                score: entry.score,
                meta,
            })
            .await?;
        let _ = st
            .engine
            .storage
            .append_audit_log("ranking_entry.dismiss", &format!("{}:{}", entry.def_key, entry.target), &json!({ "id": id }))
            .await;
    } else {
        let deleted = st.engine.storage.delete_ranking_entry(id).await?;
        if !deleted {
            return Err(ApiError::not_found(format!("ranking entry {id}")));
        }
        let _ = st
            .engine
            .storage
            .append_audit_log("ranking_entry.delete", &id.to_string(), &json!({}))
            .await;
    }
    Ok(Json(json!({ "ok": true, "id": id })))
}
// ---------------------------------------------------------------------------
// 收录管理：算法权重 / 收录列表 / 审核队列 / 用户提交
// ---------------------------------------------------------------------------

const RANKING_WEIGHTS_KEY: &str = "ranking_weights";

fn default_algorithm_weights() -> Value {
    json!({
        "version": 1,
        "channel": { "quality": 0.60, "freshness": 0.40, "tgcred_share": 0.20, "freshness_half_life_hours": 72.0 },
        "group": { "online": 0.50, "activity": 0.35, "freshness": 0.15, "freshness_half_life_hours": 168.0 },
        "video": { "quality": 0.60, "engagement": 0.40 },
        "newcomer": { "recency": 0.40, "quality": 0.60, "tgcred_share": 0.30, "window_days": 30.0 },
        "thresholds": {
            "group_min_members": 50,
            "channel_min_members": 100,
            "newcomer_min_members": 50
        }
    })
}

fn deep_merge(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                deep_merge(a.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

async fn load_algorithm_weights(st: &AdminState) -> Value {
    let mut out = default_algorithm_weights();
    if let Ok(Some(stored)) = st.engine.storage.get_setting(RANKING_WEIGHTS_KEY).await {
        deep_merge(&mut out, &stored);
    }
    out
}

fn weight(section: &Value, key: &str, fallback: f64) -> f64 {
    section
        .get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(fallback)
}

fn threshold(weights: &Value, key: &str, fallback: i32) -> i32 {
    weights
        .get("thresholds")
        .and_then(|v| v.get(key))
        .and_then(Value::as_i64)
        .unwrap_or(fallback as i64) as i32
}

fn clamp01(v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

fn freshness_hours(peer: Option<&TgPeer>, fallback_hours: f64) -> f64 {
    let Some(peer) = peer else { return 1.0 };
    let at = peer.last_message_at.unwrap_or(peer.updated_at);
    let hours = (Utc::now() - at).num_minutes().max(0) as f64 / 60.0;
    let half_life = fallback_hours.max(1.0);
    (-std::f64::consts::LN_2 * hours / half_life).exp()
}

fn peer_rating(peer: Option<&TgPeer>, members: i32, tgcred_share: f64) -> (f64, f64) {
    let members = members.max(1) as f64;
    let audience = ((members + 1.0).log10() - 2.0).clamp(0.0, 1.0) / 4.0;
    let quality = peer.map(|p| clamp01(p.quality_score)).unwrap_or(audience.max(0.35));
    let cred = peer.map(|p| clamp01(p.tgcred_score)).unwrap_or(0.5);
    let rating = clamp01((1.0 - tgcred_share) * quality + tgcred_share * cred);
    (quality, rating)
}

fn score_for_submission(
    kind: &str,
    peer: Option<&TgPeer>,
    members: i32,
    weights: &Value,
) -> f64 {
    let channel = weights.get("channel").cloned().unwrap_or(Value::Null);
    let group = weights.get("group").cloned().unwrap_or(Value::Null);
    let newcomer = weights.get("newcomer").cloned().unwrap_or(Value::Null);
    match kind {
        "channel" => {
            let (_, rating) = peer_rating(peer, members, weight(&channel, "tgcred_share", 0.2));
            let fresh = freshness_hours(peer, weight(&channel, "freshness_half_life_hours", 72.0));
            clamp01(weight(&channel, "quality", 0.6) * rating + weight(&channel, "freshness", 0.4) * fresh)
        }
        "group" => {
            let members_n = members.max(1) as f64;
            let online_ratio = peer
                .map(|p| p.online_count.max(0) as f64 / members_n)
                .unwrap_or(0.0)
                .max(1e-4);
            let online = ((online_ratio.log10() + 2.5) / 1.5).clamp(0.0, 1.0);
            let active = peer.map(|p| clamp01(p.active_posters_ratio)).unwrap_or(0.5);
            let activity = (0.6 * active + 0.4 * 0.5).clamp(0.0, 1.0);
            let fresh = freshness_hours(peer, weight(&group, "freshness_half_life_hours", 168.0));
            clamp01(
                weight(&group, "online", 0.5) * online
                    + weight(&group, "activity", 0.35) * activity
                    + weight(&group, "freshness", 0.15) * fresh,
            )
        }
        "video" => {
            let (quality, _) = peer_rating(peer, members, 0.2);
            let video = weights.get("video").cloned().unwrap_or(Value::Null);
            clamp01(weight(&video, "quality", 0.6) * quality + weight(&video, "engagement", 0.4) * 0.5)
        }
        _ => {
            let (_, rating) = peer_rating(peer, members, weight(&newcomer, "tgcred_share", 0.3));
            let recency = 1.0;
            clamp01(weight(&newcomer, "recency", 0.4) * recency + weight(&newcomer, "quality", 0.6) * rating)
        }
    }
}

fn ranking_targets_for(kind: &str, members: i32, has_video_signal: bool, weights: &Value) -> Vec<&'static str> {
    let group_min = threshold(weights, "group_min_members", 50);
    let channel_min = threshold(weights, "channel_min_members", 100);
    let newcomer_min = threshold(weights, "newcomer_min_members", 50);
    let mut out = Vec::new();
    match kind {
        "channel" => {
            if members >= channel_min {
                out.push("channel");
            }
            if has_video_signal && members >= newcomer_min {
                out.push("video");
            }
            if members >= newcomer_min {
                out.push("newcomer");
            }
        }
        "group" => {
            if members >= group_min {
                out.push("group");
            }
            if has_video_signal && members >= newcomer_min {
                out.push("video");
            }
            if members >= newcomer_min {
                out.push("newcomer");
            }
        }
        "video" => {
            out.push("video");
            if members >= newcomer_min {
                out.push("newcomer");
            }
        }
        _ => {}
    }
    out
}

fn validate_algorithm_weights(v: &Value) -> std::result::Result<(), String> {
    if !v.is_object() {
        return Err("weights must be a JSON object".to_string());
    }
    for (section, keys) in [
        ("channel", &["quality", "freshness"][..]),
        ("group", &["online", "activity", "freshness"][..]),
        ("video", &["quality", "engagement"][..]),
        ("newcomer", &["recency", "quality"][..]),
    ] {
        let obj = v
            .get(section)
            .and_then(Value::as_object)
            .ok_or_else(|| format!("missing section: {section}"))?;
        let mut sum = 0.0;
        for key in keys {
            let n = obj
                .get(*key)
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{section}.{key} must be a number"))?;
            if !(0.0..=1.0).contains(&n) {
                return Err(format!("{section}.{key} must be within 0..1"));
            }
            sum += n;
        }
        if (sum - 1.0).abs() > 0.051 {
            return Err(format!("{section} weights must sum to 1.0 (got {sum:.2})"));
        }
    }
    Ok(())
}

async fn apply_submission_to_rankings(
    st: &AdminState,
    review: &SubmissionReview,
    weights: &Value,
) -> Result<Vec<String>> {
    let mut peer = st.engine.storage.get_peer(review.chat_id).await?;
    if peer.is_none() {
        if let Some(uname) = review.chat_username.as_deref() {
            peer = st.engine.storage.find_peer_by_username(uname).await?;
        }
    }
    let kind = review
        .corrected_kind
        .as_deref()
        .unwrap_or(review.kind.as_str())
        .trim()
        .to_ascii_lowercase();
    let members = peer
        .as_ref()
        .map(|p| p.member_count)
        .unwrap_or(review.member_count)
        .max(review.member_count);
    let score = review
        .corrected_score
        .map(clamp01)
        .unwrap_or_else(|| score_for_submission(&kind, peer.as_ref(), members, weights));
    let has_video_signal = peer
        .as_ref()
        .map(|p| p.avg_views > 0.0 || p.quality_score > 0.25)
        .unwrap_or(false);
    let video_score = score_for_submission("video", peer.as_ref(), members, weights);
    let target = review
        .chat_username
        .as_deref()
        .map(|u| format!("@{}", u.trim().trim_start_matches('@')))
        .filter(|u| u.len() > 1)
        .unwrap_or_else(|| review.chat_id.to_string());
    let title = if review.chat_title.trim().is_empty() {
        target.clone()
    } else {
        review.chat_title.clone()
    };

    if let Some(mut p) = peer {
        if kind == "channel" || kind == "group" {
            p.peer_type = kind.clone();
        }
        p.status = "active".to_string();
        p.member_count = members;
        // 审核通过/认领：F/G 或未建档资源进入 E 档，新秀 30 天从此刻起算；已 E/D 保持原状。
        if !matches!(p.tier.as_str(), "D" | "E") {
            p.tier = "E".to_string();
            p.tier_since = Some(Utc::now());
        } else if p.tier == "E" && p.tier_since.is_none() {
            p.tier_since = Some(Utc::now());
        }
        p.updated_at = Utc::now();
        let _ = st.engine.storage.upsert_peer(&p).await;
    }

    let mut applied = Vec::new();
    for def_key in ranking_targets_for(&kind, members, has_video_signal, weights) {
        let existing = st.engine.storage.list_ranking_entries(def_key).await.unwrap_or_default();
        if existing.iter().any(|e| {
            e.target == target
                && e.meta
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("manual")
                    != "algorithm"
        }) {
            continue;
        }
        let entry_kind = if def_key == "video" { "video" } else { kind.as_str() };
        let entry_title = if def_key == "video" {
            format!("{title} · 视频内容")
        } else {
            title.clone()
        };
        let entry_score = if def_key == "video" { video_score } else { score };
        st.engine
            .storage
            .upsert_ranking_entry(&RankingEntry {
                id: 0,
                def_key: def_key.to_string(),
                target: target.clone(),
                title: entry_title,
                kind: entry_kind.to_string(),
                sort: 0,
                pinned: false,
                hidden: false,
                score: entry_score,
                meta: json!({
                    "source": "algorithm",
                    "submission_id": review.id,
                    "scope": if def_key == "video" { "peer_video" } else { "peer" },
                    "algorithm_score": review.algorithm_score,
                    "corrected_score": review.corrected_score,
                    "weights_version": weights.get("version").cloned().unwrap_or(json!(1)),
                }),
            })
            .await?;
        applied.push(def_key.to_string());
    }
    Ok(applied)
}

fn doc_kinds_for_collection(kind: &str) -> Vec<DocKind> {
    match kind {
        "video" => vec![DocKind::Video],
        "photo" => vec![DocKind::Photo],
        "music" => vec![DocKind::Audio],
        "message" => vec![DocKind::Post, DocKind::Article],
        "file" => vec![DocKind::File],
        "all" => vec![
            DocKind::Video,
            DocKind::Photo,
            DocKind::Audio,
            DocKind::Post,
            DocKind::Article,
            DocKind::File,
        ],
        _ => vec![],
    }
}

#[derive(Deserialize)]
pub struct CollectionItemsQuery {
    pub kind: Option<String>,
    pub status: Option<String>,
    pub resource: Option<String>,
    pub source: Option<String>,
    pub source_kind: Option<String>,
    pub channel: Option<String>,
    pub category: Option<String>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

pub async fn admin_collection_items(
    State(st): State<AdminState>,
    Query(q): Query<CollectionItemsQuery>,
) -> ApiResult {
    let kind = q.kind.as_deref().unwrap_or("all").trim().to_ascii_lowercase();
    let status = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty() && s != "all");
    let source_kind = q
        .source_kind
        .as_deref()
        .map(str::trim)
        .unwrap_or("all")
        .to_ascii_lowercase();
    let channel_filter = q
        .channel
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let source_filter = q
        .source
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .and_then(|v| v.trim_start_matches('@').parse::<i64>().ok());
    let category_filter = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .map(str::to_string);
    let limit = q.limit.unwrap_or(200).min(500);
    let raw_q = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());

    // 资源定位：?resource=<id/@username/t.me链接> 精确跳到某个频道/群组；
    // 搜索框 q 走全字段（内容、资源、受益人、机器人、ID）模糊匹配。
    let resource_raw = q
        .resource
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut resource_peer_id: Option<i64> = None;
    if let Some(raw) = resource_raw {
        let cleaned = raw
            .trim_start_matches("https://t.me/")
            .trim_start_matches("http://t.me/")
            .trim_start_matches("t.me/")
            .trim_start_matches('@')
            .trim_end_matches('/');
        if let Ok(id) = raw.trim().parse::<i64>() {
            resource_peer_id = Some(id);
        } else if !cleaned.is_empty() && !cleaned.contains('/') && !cleaned.contains(' ') {
            if let Ok(Some(peer)) = st.engine.storage.find_peer_by_username(cleaned).await {
                resource_peer_id = Some(peer.id);
            }
        }
    }
    let text_needle = raw_q.map(|s| s.trim_start_matches('@').to_ascii_lowercase());

    let hot_categories = st
        .engine
        .storage
        .list_hot_categories()
        .await
        .unwrap_or_default();
    let category_by_id: std::collections::HashMap<i64, HotCategory> =
        hot_categories.iter().cloned().map(|c| (c.id, c)).collect();
    let category_names: std::collections::HashMap<i64, String> =
        hot_categories.iter().map(|c| (c.id, c.name.clone())).collect();

    let mut rows: Vec<(chrono::DateTime<Utc>, Value)> = Vec::new();
    let mut channels_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut sources_set: std::collections::BTreeSet<i64> = std::collections::BTreeSet::new();
    let doc_kinds = doc_kinds_for_collection(&kind);
    if !doc_kinds.is_empty() {
        let docs = st
            .engine
            .storage
            .list_documents_admin(&doc_kinds, 2000, 0)
            .await?;
        let peer_ids: Vec<i64> = docs.iter().map(|d| d.peer_id).collect();
        let peers = st
            .engine
            .storage
            .get_peers_batch(&peer_ids)
            .await
            .unwrap_or_default();
        let peer_categories = st
            .engine
            .storage
            .peer_hot_categories(&peer_ids)
            .await
            .unwrap_or_default();
        let reviews = st
            .engine
            .storage
            .list_submission_reviews(None, None, 5000, 0)
            .await
            .unwrap_or_default();
        let reviews_by_chat: std::collections::HashMap<i64, SubmissionReview> =
            reviews.into_iter().map(|r| (r.chat_id, r)).collect();
        let settings_by_chat: std::collections::HashMap<i64, GroupSettings> = st
            .engine
            .storage
            .list_group_settings()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|g| (g.chat_id, g))
            .collect();
        for d in docs {
            if let Some(target) = resource_peer_id {
                if d.peer_id != target {
                    continue;
                }
            }
            let peer = peers.get(&d.peer_id);
            let resource_kind = peer.map(|p| p.peer_type.clone()).unwrap_or_default();
            if (source_kind == "channel" || source_kind == "group")
                && resource_kind != source_kind
            {
                continue;
            }
            let review = reviews_by_chat.get(&d.peer_id);
            let channel = review
                .map(|r| r.source_bot_username.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_default();
            let submitted_by = review
                .map(|r| r.submitted_by)
                .filter(|uid| *uid > 0)
                .or_else(|| {
                    settings_by_chat
                        .get(&d.peer_id)
                        .map(|g| g.owner_tg_uid)
                        .filter(|uid| *uid > 0)
                });
            if !channel.is_empty() {
                channels_set.insert(channel.clone());
            }
            if let Some(uid) = submitted_by {
                sources_set.insert(uid);
            }
            let lifecycle = content_lifecycle_status(peer, review);
            if let Some(stf) = status.as_deref() {
                if lifecycle != stf {
                    continue;
                }
            }
            if let Some(ch) = channel_filter.as_deref() {
                if channel.trim().trim_start_matches('@').to_ascii_lowercase() != ch {
                    continue;
                }
            }
            if let Some(uid) = source_filter {
                if submitted_by != Some(uid) {
                    continue;
                }
            }

            let resource_title = peer
                .map(|p| p.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| d.peer_title.clone());
            let resource_username = peer
                .and_then(|p| p.username.clone())
                .or_else(|| d.peer_username.clone());

            let mut categories: Vec<Value> = Vec::new();
            let peer_category = peer_categories.get(&d.peer_id).and_then(|v| *v);
            if let Some(cat) = peer_category.and_then(|id| category_by_id.get(&id)) {
                categories.push(json!({
                    "id": cat.id,
                    "name": cat.name,
                    "emoji": cat.emoji,
                }));
            }
            if d.is_nsfw
                && !categories
                    .iter()
                    .any(|c| c.get("name").and_then(Value::as_str) == Some("成人内容"))
            {
                categories.push(json!({
                    "id": Value::Null,
                    "name": "成人内容",
                    "emoji": "🔞",
                }));
            }
            if let Some(cat) = category_filter.as_deref() {
                let selected_name = cat
                    .parse::<i64>()
                    .ok()
                    .and_then(|id| category_names.get(&id))
                    .map(String::as_str);
                let ok = if cat == "none" {
                    peer_category.is_none() && !d.is_nsfw
                } else {
                    peer_category
                        .map(|id| id.to_string() == cat)
                        .unwrap_or(false)
                        || (d.is_nsfw && selected_name == Some("成人内容"))
                };
                if !ok {
                    continue;
                }
            }

            if let Some(needle) = text_needle.as_deref() {
                let hay = format!(
                    "{} {} {} {} {} {} {} {} {} {}",
                    d.doc_id,
                    d.title,
                    d.body,
                    d.url,
                    d.peer_id,
                    d.peer_title,
                    d.peer_username.clone().unwrap_or_default(),
                    resource_title,
                    resource_username.clone().unwrap_or_default(),
                    format!(
                        "{} {}",
                        channel,
                        submitted_by.map(|u| u.to_string()).unwrap_or_default()
                    ),
                )
                .to_ascii_lowercase();
                if !hay.contains(needle) {
                    continue;
                }
            }

            let content_kind = match d.doc_kind {
                DocKind::Audio => "music",
                DocKind::Post | DocKind::Article => "message",
                other => other.as_str(),
            };
            rows.push((
                d.indexed_at,
                json!({
                    "id": d.doc_id,
                    "kind": content_kind,
                    "title": if d.title.is_empty() { d.peer_title.clone() } else { d.title.clone() },
                    "target": d.url,
                    "detail": d.body.chars().take(160).collect::<String>(),
                    "metric": d.views,
                    "forwards": d.forwards,
                    "replies": d.replies,
                    "reactions": null,
                    "is_nsfw": d.is_nsfw,
                    "source_id": d.peer_id,
                    "source_kind": resource_kind.clone(),
                    "source_title": resource_title.clone(),
                    "source_username": resource_username.clone(),
                    "source_status": peer.map(|p| p.status.clone()).unwrap_or_default(),
                    "content_status": lifecycle,
                    "lifecycle_status": lifecycle,
                    "channel": channel,
                    "submitted_by": submitted_by,
                    "categories": categories,
                    "resource_id": d.peer_id,
                    "resource_kind": resource_kind,
                    "resource_title": resource_title,
                    "resource_username": resource_username,
                    "updated_at": d.indexed_at,
                }),
            ));
        }
    }

    rows.sort_by(|a, b| b.0.cmp(&a.0));
    rows.truncate(limit);
    let resource_info = match resource_peer_id {
        Some(id) => st
            .engine
            .storage
            .get_peer(id)
            .await
            .ok()
            .flatten()
            .map(|p| {
                json!({
                    "id": p.id,
                    "title": p.title,
                    "username": p.username,
                    "kind": p.peer_type,
                    "status": p.status,
                })
            }),
        None => None,
    };
    Ok(Json(json!({
        "kind": kind,
        "status": status.unwrap_or_else(|| "all".to_string()),
        "source_kind": source_kind,
        "resource": resource_peer_id,
        "resource_info": resource_info,
        "items": rows.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "channels": channels_set.into_iter().collect::<Vec<_>>(),
        "sources": sources_set.into_iter().map(|u| u.to_string()).collect::<Vec<_>>(),
        "categories": hot_categories.iter().map(|c| json!({ "id": c.id, "name": c.name, "emoji": c.emoji })).collect::<Vec<_>>(),
    })))
}

// ----------------------------------------------------------------------------
// Peers (频道/群组 运营列表 + 设置)
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct PeersQuery {
    kind: Option<String>,
    status: Option<String>,
    q: Option<String>,
    channel: Option<String>,
    source: Option<String>,
    content: Option<String>,
    tier: Option<String>,
    category: Option<String>,
    nsfw: Option<String>,
    blacklist: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

pub async fn admin_list_peers(
    State(st): State<AdminState>,
    Query(q): Query<PeersQuery>,
) -> ApiResult {
    let kind = q.kind.as_deref().unwrap_or("all").trim().to_ascii_lowercase();
    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty() && s != "all");
    let channel_filter = q
        .channel
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let source_filter = q
        .source
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .and_then(|v| v.trim_start_matches('@').parse::<i64>().ok());
    let content_filter = q
        .content
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|v| !v.is_empty() && v != "all");
    let tier_filter = q
        .tier
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_uppercase)
        .filter(|v| !v.is_empty() && v != "ALL");
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let offset = q.offset.unwrap_or(0);
    let needle = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let needle_norm = needle.map(|n| n.trim_start_matches('@').to_ascii_lowercase());
    let category_filter = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all")
        .map(str::to_string);
    let nsfw_filter = q
        .nsfw
        .as_deref()
        .map(str::trim)
        .unwrap_or("all")
        .to_string();
    let blacklist_filter = q
        .blacklist
        .as_deref()
        .map(str::trim)
        .unwrap_or("all")
        .to_string();

    // P0：一次取足再在内存里按生命周期/关键字过滤/分页；数据量上来后下推到 SQL。
    let peers = st
        .engine
        .storage
        .search_peers_admin(None, None, 2000, 0)
        .await?;
    let settings: std::collections::HashMap<i64, GroupSettings> = st
        .engine
        .storage
        .list_group_settings()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|g| (g.chat_id, g))
        .collect();

    let hot_categories = st
        .engine
        .storage
        .list_hot_categories()
        .await
        .unwrap_or_default();
    let category_names: std::collections::HashMap<i64, String> =
        hot_categories.iter().map(|c| (c.id, c.name.clone())).collect();
    let category_map: std::collections::HashMap<i64, &HotCategory> =
        hot_categories.iter().map(|c| (c.id, c)).collect();
    let reviews = st
        .engine
        .storage
        .list_submission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default();
    let reviews_by_chat: std::collections::HashMap<i64, SubmissionReview> =
        reviews.into_iter().map(|r| (r.chat_id, r)).collect();
    let doc_kinds_by_peer: std::collections::HashMap<i64, std::collections::BTreeSet<String>> =
        if content_filter.is_some() {
            let mut map: std::collections::HashMap<i64, std::collections::BTreeSet<String>> =
                std::collections::HashMap::new();
            let all_kinds = doc_kinds_for_collection("all");
            if let Ok(docs) = st
                .engine
                .storage
                .list_documents_admin(&all_kinds, 2000, 0)
                .await
            {
                for d in docs {
                    let ck = match d.doc_kind {
                        DocKind::Audio => "music".to_string(),
                        DocKind::Post | DocKind::Article => "message".to_string(),
                        other => other.as_str().to_string(),
                    };
                    map.entry(d.peer_id).or_default().insert(ck);
                }
            }
            map
        } else {
            std::collections::HashMap::new()
        };

    let mut rows: Vec<Value> = Vec::new();
    let mut channels_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut sources_set: std::collections::BTreeSet<i64> = std::collections::BTreeSet::new();
    let mut total = 0usize;
    let mut channels = 0usize;
    let mut groups = 0usize;
    let mut managed = 0usize;
    let mut pending = 0usize;
    for view in peers {
        let hot_category_id = view.hot_category_id;
        let p = view.peer;
        total += 1;
        if p.peer_type == "channel" {
            channels += 1;
        } else if p.peer_type == "group" {
            groups += 1;
        }
        if p.status == "pending" {
            pending += 1;
        }
        let gs = settings.get(&p.id);
        if gs.is_some() {
            managed += 1;
        }
        let review = reviews_by_chat.get(&p.id);
        let submitted_by = review
            .map(|r| r.submitted_by)
            .filter(|uid| *uid > 0)
            .or_else(|| gs.map(|g| g.owner_tg_uid).filter(|uid| *uid > 0));
        let channel = review
            .map(|r| r.source_bot_username.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        if !channel.is_empty() {
            channels_set.insert(channel.clone());
        }
        if let Some(uid) = submitted_by {
            sources_set.insert(uid);
        }
        let lifecycle = peer_lifecycle_status(&p, review);
        if let Some(nd) = needle_norm.as_deref() {
            let hay = format!(
                "{} {} {} {} {}",
                p.title,
                p.username.clone().unwrap_or_default(),
                p.id,
                channel,
                submitted_by.map(|u| u.to_string()).unwrap_or_default(),
            )
            .to_ascii_lowercase();
            if !hay.contains(nd) {
                continue;
            }
        }
        if kind != "all" && p.peer_type != kind {
            continue;
        }
        if let Some(tf) = tier_filter.as_deref() {
            if p.tier.trim().to_ascii_uppercase() != tf {
                continue;
            }
        }
        if let Some(stf) = status_filter.as_deref() {
            if lifecycle != stf {
                continue;
            }
        }
        if let Some(ch) = channel_filter.as_deref() {
            if channel.trim().trim_start_matches('@').to_ascii_lowercase() != ch {
                continue;
            }
        }
        if let Some(uid) = source_filter {
            if submitted_by != Some(uid) {
                continue;
            }
        }
        if let Some(cf) = content_filter.as_deref() {
            if !doc_kinds_by_peer
                .get(&p.id)
                .map(|kinds| kinds.contains(cf))
                .unwrap_or(false)
            {
                continue;
            }
        }
        if let Some(cat) = category_filter.as_deref() {
            let selected_name = cat
                .parse::<i64>()
                .ok()
                .and_then(|id| category_names.get(&id))
                .map(String::as_str);
            let ok = if cat == "none" {
                hot_category_id.is_none() && !p.is_nsfw
            } else {
                hot_category_id.map(|id| id.to_string() == cat).unwrap_or(false)
                    || (p.is_nsfw && selected_name == Some("成人内容"))
            };
            if !ok {
                continue;
            }
        }
        match nsfw_filter.as_str() {
            "normal" if p.is_nsfw => continue,
            "restricted" if !p.is_nsfw => continue,
            _ => {}
        }
        match blacklist_filter.as_str() {
            "yes" if p.status != "blacklisted" => continue,
            "no" if p.status == "blacklisted" => continue,
            _ => {}
        }
        let mut categories: Vec<Value> = Vec::new();
        if let Some(cat) = hot_category_id.and_then(|id| category_map.get(&id)) {
            categories.push(json!({
                "id": cat.id,
                "name": cat.name,
                "emoji": cat.emoji,
            }));
        }
        if p.is_nsfw
            && !categories
                .iter()
                .any(|c| c.get("name").and_then(Value::as_str) == Some("成人内容"))
        {
            categories.push(json!({
                "id": Value::Null,
                "name": "成人内容",
                "emoji": "🔞",
            }));
        }
        rows.push(json!({
            "id": p.id,
            "username": p.username,
            "title": p.title,
            "kind": p.peer_type,
            "status": p.status,
            "lifecycle_status": lifecycle,
            "member_count": p.member_count,
            "online_count": p.online_count,
            "quality_score": p.quality_score,
            "tgcred_score": p.tgcred_score,
            "tier": p.tier,
            "is_nsfw": p.is_nsfw,
            "doc_count": view.doc_count,
            "avg_views": p.avg_views,
            "hot_category_id": hot_category_id,
            "hot_category_name": hot_category_id.and_then(|id| category_names.get(&id).cloned()),
            "categories": categories,
            "channel": channel,
            "submitted_by": submitted_by,
            "last_message_at": p.last_message_at,
            "updated_at": p.updated_at,
            "settings": match gs {
                Some(g) => json!({
                    "managed": true,
                    "owner_tg_uid": g.owner_tg_uid,
                    "bot_is_admin": g.bot_is_admin,
                    "allow_public_index": g.allow_public_index,
                    "safe_mode": g.safe_mode,
                    "trigger_mode": g.trigger_mode,
                    "auto_delete_secs": g.auto_delete_secs,
                    "search_enabled": g.search_enabled,
                    "search_max_units": g.search_max_units,
                    "search_rate_per_user_min": g.search_rate_per_user_min,
                    "search_rate_per_chat_min": g.search_rate_per_chat_min,
                    "admin_exempt": g.admin_exempt,
                    "shield_words": g.shield_words.len(),
                    "has_welcome": g.welcome_config.is_some(),
                    "has_timed_ads": g.timed_ads.is_some(),
                    "self_promo_enabled": g.self_promo_enabled,
                }),
                None => json!({ "managed": false }),
            },
        }));
    }

    let total_filtered = rows.len();
    let page: Vec<Value> = rows.into_iter().skip(offset).take(limit).collect();
    Ok(Json(json!({
        "rows": page,
        "total": total_filtered,
        "offset": offset,
        "limit": limit,
        "summary": {
            "total": total,
            "channel": channels,
            "group": groups,
            "managed": managed,
            "pending": pending,
        },
        "categories": hot_categories
            .iter()
            .map(|c| json!({ "id": c.id, "name": c.name, "emoji": c.emoji }))
            .collect::<Vec<_>>(),
        "channels": channels_set.into_iter().collect::<Vec<_>>(),
        "sources": sources_set.into_iter().map(|u| u.to_string()).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct PeerSettingsReq {
    pub allow_public_index: Option<bool>,
    pub safe_mode: Option<bool>,
    pub trigger_mode: Option<String>,
    pub auto_delete_secs: Option<u32>,
    pub search_enabled: Option<bool>,
    pub search_max_units: Option<u32>,
    pub search_rate_per_user_min: Option<u32>,
    pub search_rate_per_chat_min: Option<u32>,
    pub admin_exempt: Option<bool>,
}

pub async fn admin_update_peer_settings(
    State(st): State<AdminState>,
    Path(chat_id): Path<i64>,
    Json(body): Json<PeerSettingsReq>,
) -> ApiResult {
    let Some(mut gs) = st.engine.storage.get_group_settings(chat_id).await? else {
        return Err(ApiError::bad_request(
            "该频道/群组尚未由机器人接管，无法修改设置",
        ));
    };
    let before = json!({
        "allow_public_index": gs.allow_public_index,
        "safe_mode": gs.safe_mode,
        "trigger_mode": gs.trigger_mode,
        "auto_delete_secs": gs.auto_delete_secs,
        "search_enabled": gs.search_enabled,
        "search_max_units": gs.search_max_units,
        "search_rate_per_user_min": gs.search_rate_per_user_min,
        "search_rate_per_chat_min": gs.search_rate_per_chat_min,
        "admin_exempt": gs.admin_exempt,
    });
    if let Some(v) = body.allow_public_index {
        gs.allow_public_index = v;
    }
    if let Some(v) = body.safe_mode {
        gs.safe_mode = v;
    }
    if let Some(mode) = body.trigger_mode {
        let mode = mode.trim().to_ascii_lowercase();
        if mode != "all" && mode != "prefix" && mode != "off" {
            return Err(ApiError::bad_request("trigger_mode 只能是 all/prefix/off"));
        }
        gs.trigger_mode = mode;
    }
    if let Some(secs) = body.auto_delete_secs {
        if secs > 86_400 {
            return Err(ApiError::bad_request("自动删除时长不能超过 24 小时"));
        }
        gs.auto_delete_secs = secs;
    }
    if let Some(v) = body.search_enabled {
        gs.search_enabled = v;
    }
    if let Some(units) = body.search_max_units {
        if units > 200 {
            return Err(ApiError::bad_request("关键词长度上限不能超过 200 单位"));
        }
        gs.search_max_units = units;
    }
    if let Some(n) = body.search_rate_per_user_min {
        if n > 10_000 {
            return Err(ApiError::bad_request("每人搜索限速超出允许范围"));
        }
        gs.search_rate_per_user_min = n;
    }
    if let Some(n) = body.search_rate_per_chat_min {
        if n > 10_000 {
            return Err(ApiError::bad_request("每群搜索限速超出允许范围"));
        }
        gs.search_rate_per_chat_min = n;
    }
    if let Some(v) = body.admin_exempt {
        gs.admin_exempt = v;
    }
    st.engine.storage.upsert_group_settings(&gs).await?;
    audit(
        &st,
        "peer.settings.update",
        &format!("peer:{chat_id}"),
        json!({ "before": before, "after": {
            "allow_public_index": gs.allow_public_index,
            "safe_mode": gs.safe_mode,
            "trigger_mode": gs.trigger_mode,
            "auto_delete_secs": gs.auto_delete_secs,
            "search_enabled": gs.search_enabled,
            "search_max_units": gs.search_max_units,
            "search_rate_per_user_min": gs.search_rate_per_user_min,
            "search_rate_per_chat_min": gs.search_rate_per_chat_min,
            "admin_exempt": gs.admin_exempt,
        }}),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn admin_claim_peer(State(st): State<AdminState>, Path(chat_id): Path<i64>) -> ApiResult {
    if st.engine.storage.get_group_settings(chat_id).await?.is_some() {
        return Err(ApiError::bad_request("该频道/群组已被接管"));
    }
    let Some(peer) = st.engine.storage.get_peer(chat_id).await? else {
        return Err(ApiError::not_found("频道/群组不存在"));
    };
    // 认领：F（已采集待认领）/G → E，开始 30 天新秀扶持；E/D 保持原档。
    if matches!(peer.tier.as_str(), "F" | "G") {
        let _ = st
            .engine
            .storage
            .set_peer_tier(peer.id, "E", Some(Utc::now()))
            .await;
    }
    let settings = GroupSettings {
        chat_id,
        chat_title: peer.title.clone(),
        chat_username: peer.username.clone(),
        owner_tg_uid: 0,
        chat_type: peer.peer_type.clone(),
        trigger_mode: "off".to_string(),
        auto_delete_secs: 0,
        allow_public_index: false,
        safe_mode: false,
        search_enabled: true,
        search_max_units: 20,
        search_rate_per_user_min: 30,
        search_rate_per_chat_min: 20,
        admin_exempt: true,
        welcome_config: None,
        captcha_enabled: false,
        shield_words: Vec::new(),
        timed_ads: None,
        menu_config: None,
        capabilities: serde_json::json!({}),
        bot_is_admin: false,
        self_promo_enabled: false,
        created_at: None,
        updated_at: None,
    };
    st.engine.storage.upsert_group_settings(&settings).await?;
    audit(
        &st,
        "peer.claim",
        &format!("peer:{chat_id}"),
        json!({ "title": peer.title, "username": peer.username }),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}


pub async fn admin_quick_peer(
    State(st): State<AdminState>,
    Path(peer_id): Path<i64>,
    Json(body): Json<Value>,
) -> ApiResult {
    let mut changed: Vec<String> = Vec::new();
    if let Some(status) = body.get("status").and_then(Value::as_str) {
        let status = status.trim();
        if !["pending", "active", "blacklisted", "dead"].contains(&status) {
            return Err(ApiError::bad_request("status 只能是 pending/active/blacklisted/dead"));
        }
        st.engine.storage.set_peer_status(peer_id, status).await?;
        changed.push(format!("status={status}"));
    }
    if let Some(v) = body.get("category_id") {
        let category = if v.is_null() { None } else { v.as_i64() };
        st.engine.storage.set_peer_category(peer_id, category).await?;
        changed.push(format!("category={category:?}"));
    }
    if let Some(is_nsfw) = body.get("is_nsfw").and_then(Value::as_bool) {
        st.engine.storage.set_peer_nsfw(peer_id, is_nsfw).await?;
        changed.push(format!("nsfw={is_nsfw}"));
    }
    if let Some(peer_type) = body.get("peer_type").and_then(Value::as_str) {
        let peer_type = peer_type.trim();
        if peer_type != "channel" && peer_type != "group" {
            return Err(ApiError::bad_request("peer_type 只能是 channel 或 group"));
        }
        st.engine.storage.set_peer_type(peer_id, peer_type).await?;
        changed.push(format!("type={peer_type}"));
    }
    if let Some(v) = body.get("hot_category_id") {
        let category = if v.is_null() { None } else { v.as_i64() };
        st.engine
            .storage
            .set_peer_hot_category(peer_id, category)
            .await?;
        changed.push(format!("hot_category={category:?}"));
    }
    if let Some(promo) = body.get("self_promo").and_then(Value::as_bool) {
        let gs = st.engine.storage.get_group_settings(peer_id).await?;
        let mut gs = match gs {
            Some(g) => g,
            None => {
                let Some(peer) = st.engine.storage.get_peer(peer_id).await? else {
                    return Err(ApiError::not_found("频道/群组不存在"));
                };
                GroupSettings {
                    chat_id: peer_id,
                    chat_title: peer.title.clone(),
                    chat_username: peer.username.clone(),
                    owner_tg_uid: 0,
                    chat_type: peer.peer_type.clone(),
                    trigger_mode: "off".to_string(),
                    auto_delete_secs: 0,
                    allow_public_index: false,
                    safe_mode: false,
                    search_enabled: true,
                    search_max_units: 20,
                    search_rate_per_user_min: 30,
                    search_rate_per_chat_min: 20,
                    admin_exempt: true,
                    welcome_config: None,
                    captcha_enabled: false,
                    shield_words: Vec::new(),
                    timed_ads: None,
                    menu_config: None,
                    capabilities: serde_json::json!({}),
                    bot_is_admin: false,
                    self_promo_enabled: false,
                    created_at: None,
                    updated_at: None,
                }
            }
        };
        gs.self_promo_enabled = promo;
        st.engine.storage.upsert_group_settings(&gs).await?;
        changed.push(format!("self_promo={promo}"));
    }
    audit(
        &st,
        "peer.quick",
        &format!("peer:{peer_id}"),
        json!({ "changes": changed }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "changes": changed })))
}

#[derive(Deserialize)]
pub struct SubmissionReviewsQuery {
    pub status: Option<String>,
    pub kind: Option<String>,
    pub category: Option<String>,
    pub channel: Option<String>,
    pub source: Option<String>,
    pub content: Option<String>,
    pub peer: Option<i64>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

fn submission_capabilities(gs: Option<&GroupSettings>) -> Vec<Value> {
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

fn merge_submission_snapshot(existing: &Value, fallback: Value) -> Value {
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

pub async fn admin_list_submission_reviews(
    State(st): State<AdminState>,
    Query(q): Query<SubmissionReviewsQuery>,
) -> ApiResult {
    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty() && s != "all");
    let kind = q
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let limit = q.limit.unwrap_or(200).min(500);
    let needle = q
        .q
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.trim_start_matches('@').to_lowercase());
    let channel_filter = q
        .channel
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let source_filter = q
        .source
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .and_then(|v| v.trim_start_matches('@').parse::<i64>().ok());
    let category_filter = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .map(str::to_string);
    let content_filter = q
        .content
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|v| !v.is_empty() && v != "all");
    let peer_filter = q.peer;

    let fetched = st
        .engine
        .storage
        .list_submission_reviews(None, kind, 2000, 0)
        .await?;
    let mut all_channels_set = std::collections::BTreeSet::new();
    let mut all_sources_set = std::collections::BTreeSet::new();
    for r in &fetched {
        let ch = r
            .source_bot_username
            .trim()
            .trim_start_matches('@')
            .to_string();
        if !ch.is_empty() {
            all_channels_set.insert(ch);
        }
        if r.submitted_by > 0 {
            all_sources_set.insert(r.submitted_by.to_string());
        }
    }

    let ids_all: Vec<i64> = fetched.iter().map(|r| r.chat_id).collect();
    let peers = st
        .engine
        .storage
        .get_peers_batch(&ids_all)
        .await
        .unwrap_or_default();
    let peer_categories = st
        .engine
        .storage
        .peer_hot_categories(&ids_all)
        .await
        .unwrap_or_default();
    let hot_categories = st
        .engine
        .storage
        .list_hot_categories()
        .await
        .unwrap_or_default();
    let category_map: std::collections::HashMap<i64, &HotCategory> =
        hot_categories.iter().map(|c| (c.id, c)).collect();
    let settings_map: std::collections::HashMap<i64, GroupSettings> = st
        .engine
        .storage
        .list_group_settings()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|g| (g.chat_id, g))
        .collect();
    let doc_kinds_by_peer: std::collections::HashMap<i64, std::collections::BTreeSet<String>> =
        if content_filter.is_some() {
            let mut map: std::collections::HashMap<i64, std::collections::BTreeSet<String>> =
                std::collections::HashMap::new();
            let all_kinds = doc_kinds_for_collection("all");
            if let Ok(docs) = st
                .engine
                .storage
                .list_documents_admin(&all_kinds, 2000, 0)
                .await
            {
                for d in docs {
                    let ck = match d.doc_kind {
                        DocKind::Audio => "music".to_string(),
                        DocKind::Post | DocKind::Article => "message".to_string(),
                        other => other.as_str().to_string(),
                    };
                    map.entry(d.peer_id).or_default().insert(ck);
                }
            }
            map
        } else {
            std::collections::HashMap::new()
        };

    let mut rows: Vec<(SubmissionReview, &'static str)> = Vec::new();
    for review in fetched {
        let peer = peers.get(&review.chat_id);
        let lifecycle = review_lifecycle_status(peer, &review);
        if let Some(pid) = peer_filter {
            if review.chat_id != pid {
                continue;
            }
        }
        if let Some(ch) = channel_filter.as_deref() {
            if review
                .source_bot_username
                .trim()
                .trim_start_matches('@')
                .to_ascii_lowercase()
                != ch
            {
                continue;
            }
        }
        if let Some(uid) = source_filter {
            if review.submitted_by != uid {
                continue;
            }
        }
        if let Some(cf) = content_filter.as_deref() {
            if !doc_kinds_by_peer
                .get(&review.chat_id)
                .map(|kinds| kinds.contains(cf))
                .unwrap_or(false)
            {
                continue;
            }
        }
        if let Some(stf) = status_filter.as_deref() {
            if lifecycle != stf {
                continue;
            }
        }
        if let Some(cat) = category_filter.as_deref() {
            let peer_category = peer_categories
                .get(&review.chat_id)
                .and_then(|v| *v);
            if cat == "none" {
                let ok = peer
                    .map(|p| peer_category.is_none() && !p.is_nsfw)
                    .unwrap_or(true);
                if !ok {
                    continue;
                }
            } else {
                let selected_id = cat.parse::<i64>().ok();
                let selected_name = selected_id
                    .and_then(|id| category_map.get(&id))
                    .map(|c| c.name.as_str());
                let ok = peer
                    .map(|p| {
                        peer_category == selected_id
                            || (p.is_nsfw && selected_name == Some("成人内容"))
                    })
                    .unwrap_or(false);
                if !ok {
                    continue;
                }
            }
        }
        if let Some(needle) = needle.as_deref() {
            let hay = format!(
                "{} {} {} {} {}",
                review.chat_title.to_lowercase(),
                review
                    .chat_username
                    .as_deref()
                    .map(str::to_lowercase)
                    .unwrap_or_default(),
                review.chat_id,
                review.submitted_by,
                review.source_bot_username.to_lowercase(),
            );
            if !hay.contains(needle) {
                continue;
            }
        }
        rows.push((review, lifecycle));
    }
    rows.truncate(limit);
    let ids: Vec<i64> = rows.iter().map(|(r, _)| r.chat_id).collect();
    let metrics = st
        .engine
        .storage
        .peer_window_stats(&ids, 3)
        .await
        .unwrap_or_default();
    let daily = st
        .engine
        .storage
        .peer_daily_stats(&ids, 3)
        .await
        .unwrap_or_default();
    let now = Utc::now();
    let mut out: Vec<Value> = Vec::with_capacity(rows.len());
    for (review, lifecycle) in rows {
        let observation = st
            .engine
            .storage
            .get_submission_observation(review.id)
            .await
            .ok()
            .flatten();
        let peer = peers.get(&review.chat_id);
        let settings = settings_map.get(&review.chat_id);
        let live_bot_admin = settings
            .map(|g| g.bot_is_admin)
            .unwrap_or(review.bot_admin);
        let window = metrics.get(&review.chat_id);
        let score = observation
            .as_ref()
            .map(|o| o.metric_score)
            .filter(|s| *s > 0.0)
            .unwrap_or(review.algorithm_score);
        let wait_hours = review
            .created_at
            .map(|t| (now - t).num_minutes() as f64 / 60.0)
            .unwrap_or(0.0);

        let mut categories: Vec<Value> = Vec::new();
        let peer_category = peer_categories
            .get(&review.chat_id)
            .and_then(|v| *v);
        if let Some(cat) = peer_category.and_then(|id| category_map.get(&id)) {
            categories.push(json!({
                "id": cat.id,
                "name": cat.name,
                "emoji": cat.emoji,
            }));
        }
        if peer.map(|p| p.is_nsfw).unwrap_or(false)
            && !categories
                .iter()
                .any(|c| c.get("name").and_then(Value::as_str) == Some("成人内容"))
        {
            categories.push(json!({
                "id": Value::Null,
                "name": "成人内容",
                "emoji": "🔞",
            }));
        }

        let snap_tgcred = review
            .snapshot
            .get("tgcred_score")
            .and_then(Value::as_f64);
        let snap_quality = review
            .snapshot
            .get("quality_score")
            .and_then(Value::as_f64);
        let tgcred_score = peer.map(|p| p.tgcred_score).or(snap_tgcred);
        let quality_score = peer.map(|p| p.quality_score).or(snap_quality);
        let grade = peer
            .map(|p| p.tier.clone())
            .or_else(|| {
                review
                    .snapshot
                    .get("grade")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });

        let fallback_snapshot = json!({
            "channel": review.source_bot_username.clone(),
            "source": review.submitted_by,
            "kind": review.kind.clone(),
            "chat_title": review.chat_title.clone(),
            "chat_username": review.chat_username.clone(),
            "member_count": peer.map(|p| p.member_count).unwrap_or(review.member_count),
            "tgcred_score": peer.map(|p| p.tgcred_score).unwrap_or(0.0),
            "quality_score": peer.map(|p| p.quality_score).unwrap_or(0.5),
            "grade": grade.clone(),
            "score": score,
            "categories": categories.clone(),
            "is_nsfw": peer.map(|p| p.is_nsfw).unwrap_or(false),
            "captured_at": now,
        });
        let snapshot = merge_submission_snapshot(&review.snapshot, fallback_snapshot);

        let mut value = serde_json::to_value(&review).unwrap_or_else(|_| json!({}));
        if let Some(obj) = value.as_object_mut() {
            obj.insert("observation".into(), json!(observation));
            obj.insert("metrics".into(), json!(window));
            obj.insert(
                "daily".into(),
                json!(daily.get(&review.chat_id).cloned().unwrap_or_default()),
            );
            obj.insert(
                "capabilities".into(),
                json!(submission_capabilities(settings)),
            );
            obj.insert("live_bot_admin".into(), json!(live_bot_admin));
            obj.insert("wait_hours".into(), json!(wait_hours));
            obj.insert("grade".into(), json!(grade));
            obj.insert("score".into(), json!(score));
            obj.insert(
                "is_nsfw".into(),
                json!(peer.map(|p| p.is_nsfw).unwrap_or(false)),
            );
            obj.insert(
                "avg_views".into(),
                json!(peer.map(|p| p.avg_views).unwrap_or(0.0)),
            );
            obj.insert("channel".into(), json!(review.source_bot_username.clone()));
            obj.insert("tgcred_score".into(), json!(tgcred_score));
            obj.insert("quality_score".into(), json!(quality_score));
            obj.insert("categories".into(), json!(categories));
            obj.insert("snapshot".into(), snapshot);
            obj.insert("lifecycle_status".into(), json!(lifecycle));
        }
        out.push(value);
    }
    Ok(Json(json!({
        "reviews": out,
        "channels": all_channels_set.into_iter().collect::<Vec<_>>(),
        "sources": all_sources_set.into_iter().collect::<Vec<_>>(),
        "categories": hot_categories
            .iter()
            .map(|c| json!({ "id": c.id, "name": c.name, "emoji": c.emoji, "enabled": c.enabled }))
            .collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct ReviewSubmissionReq {
    pub approve: bool,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub corrected_kind: Option<String>,
    #[serde(default)]
    pub corrected_score: Option<f64>,
}

pub async fn admin_review_submission(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<ReviewSubmissionReq>,
) -> ApiResult {
    if !body.approve && body.note.trim().is_empty() {
        return Err(ApiError::bad_request("驳回必须填写原因"));
    }
    let review = st
        .engine
        .storage
        .get_submission_review(id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("submission review #{id}")))?;
    if review.status != "pending" && review.status != "observing" {
        return Err(ApiError::bad_request("该申请已经处理过"));
    }
    if body.approve && !review.bot_admin {
        return Err(ApiError::bad_request("机器人不是群组/频道管理员，不能通过收录"));
    }
    if body.approve {
        if let Some(gs) = st.engine.storage.get_group_settings(review.chat_id).await? {
            if !gs.bot_is_admin {
                return Err(ApiError::bad_request("机器人已被取消管理员，不能通过收录"));
            }
        }
    }
    let corrected_kind = body
        .corrected_kind
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    if let Some(k) = corrected_kind.as_deref() {
        if !matches!(k, "channel" | "group" | "video") {
            return Err(ApiError::bad_request("corrected_kind must be channel/group/video"));
        }
    }
    if let Some(score) = body.corrected_score {
        if !(0.0..=1.0).contains(&score) {
            return Err(ApiError::bad_request("corrected_score must be within 0..1"));
        }
    }
    let status = if body.approve { "approved" } else { "rejected" };
    let updated = st
        .engine
        .storage
        .review_submission(
            id,
            status,
            corrected_kind.as_deref(),
            body.corrected_score,
            body.note.trim(),
            0,
        )
        .await?
        .ok_or_else(|| ApiError::not_found(format!("submission review #{id}")))?;

    if let Ok(Some(mut obs)) = st.engine.storage.get_submission_observation(review.id).await {
        obs.decided_at = Some(Utc::now());
        obs.last_checked_at = Some(Utc::now());
        obs.decision_source = "manual".to_string();
        let _ = st.engine.storage.upsert_submission_observation(&obs).await;
    }

    let _ = st
        .engine
        .storage
        .record_peer_review(&PeerReview {
            peer_id: review.chat_id,
            verdict: if body.approve { "accept" } else { "reject" }.to_string(),
            reason_code: "admin".to_string(),
            source: "admin".to_string(),
            note: body.note.trim().to_string(),
            reviewed_at: Utc::now(),
        })
        .await;

    let weights = load_algorithm_weights(&st).await;
    let ranking_targets = if body.approve {
        apply_submission_to_rankings(&st, &updated, &weights).await?
    } else {
        Vec::new()
    };
    capture_submission_snapshot(
        &st,
        &updated,
        updated.corrected_score.unwrap_or(updated.algorithm_score),
    )
    .await;
    audit(
        &st,
        if body.approve { "submission.approve" } else { "submission.reject" },
        &format!("submission:{id}"),
        json!({ "chat_id": review.chat_id, "kind": review.kind, "ranking_targets": ranking_targets }),
    )
    .await;
    Ok(Json(json!({
        "ok": true,
        "review": updated,
        "ranking_targets": ranking_targets,
    })))
}

pub async fn admin_get_algorithm_weights(State(st): State<AdminState>) -> ApiResult {
    Ok(Json(json!({ "weights": load_algorithm_weights(&st).await })))
}

pub async fn admin_set_algorithm_weights(
    State(st): State<AdminState>,
    Json(body): Json<Value>,
) -> ApiResult {
    let weights = match body.get("weights") {
        Some(v) => v.clone(),
        None => body.clone(),
    };
    validate_algorithm_weights(&weights).map_err(ApiError::bad_request)?;
    st.engine
        .storage
        .put_setting(RANKING_WEIGHTS_KEY, &weights)
        .await?;
    audit(&st, "ranking_weights.update", RANKING_WEIGHTS_KEY, weights.clone()).await;
    Ok(Json(json!({ "ok": true, "weights": weights })))
}

#[derive(Deserialize)]
pub struct ApplyIndexingReq {
    pub chat_id: i64,
}

/// Miniapp：群主/频道主在确认机器人已是管理员后提交收录申请。
pub async fn apply_group_indexing(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<ApplyIndexingReq>,
) -> ApiResult {
    let Some(uid) = crate::webapp_session(&headers, &st).await.map(|s| s.uid) else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let Some(gs) = st.engine.storage.get_group_settings(req.chat_id).await? else {
        return Err(ApiError::not_found(format!("chat {}", req.chat_id)));
    };
    if gs.owner_tg_uid != uid {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "not the owner of this chat"));
    }
    if !gs.bot_is_admin {
        return Err(ApiError::bad_request(
            "请先把机器人拉进群组/频道并设为管理员，再提交收录申请",
        ));
    }
    let username = gs
        .chat_username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::bad_request("频道/群组需要公开用户名才能提交收录"))?;
    let target = format!("@{}", username.trim_start_matches('@'));
    let parsed = SnowballTarget::parse_single(&target)
        .ok_or_else(|| ApiError::bad_request("无法识别的频道/群组用户名"))?;
    let kind = if gs.chat_type.eq_ignore_ascii_case("channel") {
        "channel"
    } else {
        "group"
    };
    if let Some(existing) = st
        .engine
        .storage
        .get_submission_review_by_chat(gs.chat_id)
        .await?
    {
        if existing.status == "approved" {
            return Ok(Json(json!({ "ok": true, "status": "approved", "queued": false, "already": true })));
        }
        if existing.status == "pending" {
            return Ok(Json(json!({ "ok": true, "status": "pending", "queued": false, "already": true })));
        }
    }
    let peer = st
        .engine
        .storage
        .find_peer_by_username(username)
        .await
        .ok()
        .flatten();
    let members = peer
        .as_ref()
        .map(|p| p.member_count)
        .unwrap_or(0)
        .max(0);
    let weights = load_algorithm_weights(&st).await;
    let score = score_for_submission(kind, peer.as_ref(), members, &weights);
    let review = st
        .engine
        .storage
        .upsert_submission_review(&SubmissionReview {
            id: 0,
            chat_id: gs.chat_id,
            chat_username: Some(username.trim_start_matches('@').to_string()),
            chat_title: gs.chat_title.clone(),
            kind: kind.to_string(),
            submitted_by: uid,
            member_count: members,
            bot_admin: true,
            status: "pending".to_string(),
            review_note: String::new(),
            corrected_kind: None,
            corrected_score: None,
            algorithm_score: score,
            reviewed_by: None,
            reviewed_at: None,
            created_at: None,
            updated_at: None,
            source_bot_username: st
                .config
                .bot_endpoints
                .first()
                .map(|b| b.username.clone())
                .unwrap_or_default(),
            snapshot: json!({
                "channel": st.config.bot_endpoints.first().map(|b| b.username.clone()).unwrap_or_default(),
                "source": uid,
                "kind": kind,
                "chat_title": gs.chat_title.clone(),
                "chat_username": username.trim_start_matches('@'),
                "member_count": members,
                "captured_at": Utc::now(),
            }),
        })
        .await?;
    let queued = st
        .engine
        .storage
        .enqueue_crawl_task(parsed.to_crawl_task("owner_submit", 90, Some(uid)))
        .await
        .unwrap_or(false);
    audit(
        &st,
        "submission.create",
        &format!("chat:{}", gs.chat_id),
        json!({ "kind": kind, "queued": queued, "member_count": members }),
    )
    .await;
    Ok(Json(json!({
        "ok": true,
        "status": review.status,
        "queued": queued,
        "member_count": members,
    })))
}

// P3: federation snapshots (aggregate section), collector nodes, agent tasks
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
struct FederationItemReq {
    username: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    member_count: i32,
    #[serde(default)]
    kind: String,
}

#[derive(Deserialize)]
struct FederationSnapshotReq {
    keyword: String,
    #[serde(default)]
    engine: String,
    #[serde(default)]
    ttl_secs: Option<i64>,
    items: Vec<FederationItemReq>,
}

async fn create_federation_snapshot(
    State(st): State<AdminState>,
    Json(body): Json<FederationSnapshotReq>,
) -> ApiResult {
    let keyword = body.keyword.trim();
    if keyword.is_empty() {
        return Err(ApiError::bad_request("keyword is required"));
    }
    let engine = if body.engine.trim().is_empty() {
        "aggregate".to_string()
    } else {
        body.engine.trim().to_string()
    };
    let ttl_secs = body.ttl_secs.unwrap_or(3600).clamp(60, 7 * 24 * 3600);
    let items: Vec<FederatedItem> = body
        .items
        .into_iter()
        .filter(|i| !i.username.trim().trim_start_matches('@').is_empty())
        .map(|i| FederatedItem {
            id: 0,
            snapshot_id: 0,
            position: 0,
            username: i.username.trim().trim_start_matches('@').to_string(),
            title: i.title,
            member_count: i.member_count,
            kind: if i.kind.trim().is_empty() { "channel".into() } else { i.kind.trim().to_string() },
            state: "federated".to_string(),
        })
        .collect();
    let snapshot_id = st.engine.storage.save_keyword_snapshot(keyword, &engine, &items, ttl_secs).await?;

    // Every aggregated result is also a discovered link (link-only; harvest gated by switch).
    let links: Vec<DiscoveryLink> = items
        .iter()
        .map(|i| DiscoveryLink {
            id: 0,
            keyword: keyword.to_string(),
            source: "aggregate".to_string(),
            username: i.username.clone(),
            title: i.title.clone(),
            member_count: i.member_count,
            kind: i.kind.clone(),
            harvest_state: "pending".to_string(),
            discovered_at: None,
        })
        .collect();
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
        "federation.snapshot.create",
        &format!("snapshot:{snapshot_id}"),
        json!({ "keyword": keyword, "items": items.len(), "recorded_links": recorded, "queued": queued }),
    )
    .await;
    Ok(Json(json!({
        "snapshot_id": snapshot_id,
        "keyword": keyword,
        "items": items.len(),
        "ttl_secs": ttl_secs,
        "recorded_links": recorded,
        "queued": queued,
    })))
}

/// Public: the aggregate ("federated") section for a keyword reads the latest snapshot only.
pub async fn public_federation_snapshot(
    State(st): State<AdminState>,
    Query(q): Query<KeywordTargetQuery>,
) -> ApiResult {
    let Some(keyword) = q.keyword.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(ApiError::bad_request("keyword query parameter is required"));
    };
    match st.engine.storage.latest_keyword_snapshot(keyword).await? {
        Some((snap, items)) => Ok(Json(json!({
            "section": "federated",
            "available": true,
            "keyword": keyword,
            "snapshot_id": snap.id,
            "engine": snap.engine,
            "fetched_at": snap.fetched_at,
            "expires_at": snap.expires_at,
            "items": items,
        }))),
        None => Ok(Json(json!({
            "section": "federated",
            "available": false,
            "keyword": keyword,
            "items": [],
        }))),
    }
}

async fn get_federation_snapshot_admin(
    State(st): State<AdminState>,
    Query(q): Query<KeywordTargetQuery>,
) -> ApiResult {
    public_federation_snapshot(State(st), Query(q)).await
}

async fn list_collector_nodes_admin(State(st): State<AdminState>) -> ApiResult {
    let nodes = st.engine.storage.list_collector_nodes(200).await?;
    Ok(Json(json!({ "nodes": nodes })))
}

#[derive(Deserialize)]
pub struct AgentHeartbeatReq {
    pub node_id: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

/// Public (agent-facing): node heartbeat.
pub async fn agent_heartbeat(
    State(st): State<AdminState>,
    Json(body): Json<AgentHeartbeatReq>,
) -> ApiResult {
    let node_id = body.node_id.trim();
    if node_id.is_empty() {
        return Err(ApiError::bad_request("node_id is required"));
    }
    let node = st.engine.storage.upsert_collector_node(node_id, &body.capabilities).await?;
    Ok(Json(json!({ "ok": true, "node": node })))
}

#[derive(Deserialize)]
pub struct AgentClaimReq {
    pub node_id: String,
    #[serde(default)]
    pub lease_secs: Option<i64>,
}

/// Public (agent-facing): claim one crawl task with a lease.
pub async fn agent_claim_task(
    State(st): State<AdminState>,
    Json(body): Json<AgentClaimReq>,
) -> ApiResult {
    let node_id = body.node_id.trim();
    if node_id.is_empty() {
        return Err(ApiError::bad_request("node_id is required"));
    }
    let lease_secs = body.lease_secs.unwrap_or(300).clamp(30, 3600);
    match st.engine.storage.claim_crawl_task_for_node(node_id, lease_secs).await? {
        Some((id, task)) => Ok(Json(json!({
            "task": { "id": id, "target": task.target, "source": task.source, "priority": task.priority }
        }))),
        None => Ok(Json(json!({ "task": null }))),
    }
}

#[derive(Deserialize)]
pub struct AgentCompleteReq {
    pub state: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Public (agent-facing): report a claimed task's outcome (`resolved`/`failed`/…).
pub async fn agent_complete_task(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<AgentCompleteReq>,
) -> ApiResult {
    let state = body.state.trim();
    if state.is_empty() {
        return Err(ApiError::bad_request("state is required"));
    }
    let ok = st
        .engine
        .storage
        .complete_crawl_task_by_id(id, state, body.reason.as_deref())
        .await?;
    if !ok {
        return Err(ApiError::not_found(format!("crawl task {id}")));
    }
    Ok(Json(json!({ "ok": true, "id": id, "state": state })))
}

// ----------------------------------------------------------------------------
// P3: menu orchestration + rankings
// ----------------------------------------------------------------------------

async fn list_menu_items_admin(State(st): State<AdminState>) -> ApiResult {
    Ok(Json(json!({ "menu_items": st.engine.storage.list_menu_items().await? })))
}

async fn preview_menu_admin(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let username = st
        .config
        .bot_endpoints
        .first()
        .map(|b| b.username.clone())
        .unwrap_or_else(|| "sousou_bot".to_string());
    let public_base_url = st.config.public_base_url.clone();
    // 可选：预览真实用户上下文（默认 uid=0 的匿名管理员）。
    let uid = q.get("uid").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
    let display_name = q
        .get("name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "超级管理员".to_string());
    if let Some(cap) = q.get("capability").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let args = q.get("args").map(String::as_str).unwrap_or("");
        return match sousou_bot::handlers::preview_capability(
            st.engine.clone(),
            st.payment.clone(),
            &username,
            public_base_url,
            uid,
            &display_name,
            cap,
            args,
        )
        .await
        {
            Some(page) => Ok(Json(json!(page))),
            None => Err(ApiError::not_found(format!("capability {cap}"))),
        };
    }
    if let Some(node_id) = q.get("node_id").and_then(|v| v.parse::<i64>().ok()) {
        match sousou_bot::handlers::preview_menu_node(
            st.engine.clone(),
            st.payment.clone(),
            &username,
            public_base_url,
            uid,
            &display_name,
            node_id,
        )
        .await
        {
            Some(page) => Ok(Json(json!(page))),
            None => Err(ApiError::not_found(format!("menu node {node_id}"))),
        }
    } else {
        let root = sousou_bot::handlers::preview_menu_root(
            st.engine.clone(),
            st.payment.clone(),
            &username,
            public_base_url,
            uid,
            &display_name,
        )
        .await;
        Ok(Json(json!(root)))
    }
}

async fn get_menu_root_admin(State(st): State<AdminState>) -> ApiResult {
    let text = st
        .engine
        .storage
        .get_setting("bot_menu_root_text")
        .await?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    let hint = st
        .engine
        .storage
        .get_setting("bot_menu_start_hint")
        .await?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    Ok(Json(json!({ "text": text, "hint": hint })))
}

#[derive(Deserialize)]
struct MenuRootReq {
    #[serde(default)]
    text: String,
    #[serde(default)]
    hint: Option<String>,
}

async fn set_menu_root_admin(State(st): State<AdminState>, Json(body): Json<MenuRootReq>) -> ApiResult {
    let text = body.text.trim().to_string();
    if !text.is_empty() {
        sousou_bot::body_vars::validate_template(&text, "root")
            .map_err(|e| ApiError::bad_request(format!("body template: {e}")))?;
    }
    st.engine
        .storage
        .put_setting("bot_menu_root_text", &json!(text))
        .await?;
    let hint = body.hint.map(|s| s.trim().to_string());
    if let Some(h) = &hint {
        if !h.is_empty() {
            sousou_bot::body_vars::validate_template(h, "start_hint")
                .map_err(|e| ApiError::bad_request(format!("body template: {e}")))?;
        }
        st.engine
            .storage
            .put_setting("bot_menu_start_hint", &json!(h))
            .await?;
    }
    let saved_hint = st
        .engine
        .storage
        .get_setting("bot_menu_start_hint")
        .await?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    audit(&st, "menu.root.update", "menu_root", json!({})).await;
    Ok(Json(json!({ "text": text, "hint": saved_hint })))
}

fn menu_template_key<'a>(kind: &str, payload: &'a serde_json::Value) -> Option<&'a str> {
    match kind {
        "submenu" => Some("submenu"),
        "builtin" => {
            let page = payload.get("page").and_then(|v| v.as_str())?;
            Some(if page == "earn_invite" { "me_invite" } else { page })
        }
        "hot_keywords" => Some("hot_keywords"),
        "category_list" => Some("category_list"),
        "ranking_index" => Some("ranking_index"),
        "ranking_board" => Some("ranking_board"),
        "page" => Some("help"),
        "action" => match payload.get("action").and_then(|v| v.as_str()) {
            Some("me") => Some("me_overview"),
            Some("earn") => Some("earn"),
            Some("group_manage") => Some("me_assets_group"),
            Some("channel_manage") => Some("me_assets_channel"),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Deserialize)]
struct MenuItemReq {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    parent_id: Option<i64>,
    #[serde(default)]
    slot: i32,
    #[serde(default)]
    sort: i32,
    label: String,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    body_text: String,
    kind: String,
    #[serde(default)]
    payload: Option<serde_json::Value>,
    #[serde(default)]
    visibility: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

async fn upsert_menu_item_admin(State(st): State<AdminState>, Json(body): Json<MenuItemReq>) -> ApiResult {
    if body.label.trim().is_empty() || body.kind.trim().is_empty() {
        return Err(ApiError::bad_request("label and kind are required"));
    }
    let kind = body.kind.trim();
    match kind {
        "hot_keywords"
        | "category_list"
        | "ranking_index"
        | "ranking_board"
        | "page"
        | "action"
        | "submenu"
        | "builtin"
        | "url"
        | "webapp"
        | "capability" => {}
        other => return Err(ApiError::bad_request(format!("unsupported menu kind: {other}"))),
    }
    let payload = body.payload.unwrap_or_else(|| json!({}));
    if let Some(mode) = payload.get("mode").and_then(|v| v.as_str()) {
        if !matches!(mode, "inline" | "new_message") {
            return Err(ApiError::bad_request("payload.mode must be inline or new_message"));
        }
    }
    match kind {
        "ranking_board" => {
            let board = payload.get("board").and_then(|v| v.as_str()).unwrap_or("");
            if !matches!(board, "newcomer" | "channel" | "group" | "video") {
                return Err(ApiError::bad_request(
                    "ranking_board payload.board must be newcomer|channel|group|video",
                ));
            }
        }
        "action" => {
            let action = payload.get("action").and_then(|v| v.as_str()).unwrap_or("");
            if !matches!(
                action,
                "me" | "earn" | "group_manage" | "channel_manage" | "add_to_group" | "add_to_channel"
            ) {
                return Err(ApiError::bad_request(
                    "action payload.action must be me|earn|group_manage|channel_manage|add_to_group|add_to_channel",
                ));
            }
        }
        "builtin" => {
            let page = payload.get("page").and_then(|v| v.as_str()).unwrap_or("");
            if sousou_bot::pages::builtin_page_spec(page).is_none() {
                return Err(ApiError::bad_request(format!("unsupported builtin page: {page}")));
            }
        }
        "url" | "webapp" => {
            let url = payload.get("url").and_then(|v| v.as_str()).unwrap_or("");
            if !url.starts_with("https://") {
                return Err(ApiError::bad_request("url/webapp payload.url must start with https://"));
            }
        }
        "capability" => {
            let cap_id = payload.get("capability").and_then(|v| v.as_str()).unwrap_or("");
            // 已登记能力均可挂载：Ready 走真实实现，Planned 由统一 planned_page 渲染“筹备中”。
            if sousou_bot::capabilities::find(cap_id).is_none() {
                return Err(ApiError::bad_request(format!("unknown capability: {cap_id}")));
            }
            if let Some(args) = payload.get("args").and_then(|v| v.as_str()) {
                if args.len() > 32 || args.chars().any(|c| c.is_control() || c == ':') {
                    return Err(ApiError::bad_request(
                        "capability payload.args must be <= 32 chars without control chars or ':'",
                    ));
                }
            }
        }
        _ => {}
    }
    let body_text_trimmed = body.body_text.trim();
    if !body_text_trimmed.is_empty() {
        let tpl_key = menu_template_key(kind, &payload).unwrap_or("");
        sousou_bot::body_vars::validate_template(body_text_trimmed, tpl_key)
            .map_err(|e| ApiError::bad_request(format!("body template: {e}")))?;
    }

    let visibility = match body.visibility.trim() {
        "" | "all" => "all".to_string(),
        "private" => "private".to_string(),
        other => return Err(ApiError::bad_request(format!("unsupported visibility: {other}"))),
    };

    // Validate parent link & prevent cycles.
    let all_items = st.engine.storage.list_menu_items().await?;
    if let Some(pid) = body.parent_id {
        if body.id > 0 && pid == body.id {
            return Err(ApiError::bad_request("menu item cannot be its own parent"));
        }
        if !all_items.iter().any(|m| m.id == pid) {
            return Err(ApiError::bad_request(format!("parent menu item {pid} not found")));
        }
        if body.id > 0 {
            let mut cursor = Some(pid);
            let mut guard = 0;
            while let Some(cid) = cursor {
                if cid == body.id {
                    return Err(ApiError::bad_request("menu parent cycle detected"));
                }
                cursor = all_items.iter().find(|m| m.id == cid).and_then(|m| m.parent_id);
                guard += 1;
                if guard > 64 {
                    return Err(ApiError::bad_request("menu tree is too deep"));
                }
            }
        }
    }

    // 菜单契约：同一父节点下同一 slot 最多 5 个按钮（与后台编排器一致）。
    if body.slot >= 0 {
        let row_count = all_items
            .iter()
            .filter(|m| m.parent_id == body.parent_id && m.slot == body.slot && m.id != body.id)
            .count();
        if row_count >= 5 {
            return Err(ApiError::bad_request("menu row already has 5 buttons (max 5 per row)"));
        }
    }

    let saved = st
        .engine
        .storage
        .upsert_menu_item(&MenuItem {
            id: body.id,
            parent_id: body.parent_id,
            slot: body.slot,
            sort: body.sort,
            label: body.label.trim().to_string(),
            icon: body.icon.trim().to_string(),
            body_text: body.body_text.trim().to_string(),
            kind: kind.to_string(),
            payload,
            visibility,
            enabled: body.enabled,
        })
        .await?;
    audit(&st, "menu.item.upsert", &format!("menu_item:{}", saved.id), json!({ "label": saved.label })).await;
    Ok(Json(json!({ "menu_item": saved })))
}

async fn delete_menu_item_admin(State(st): State<AdminState>, Path(id): Path<i64>) -> ApiResult {
    if !st.engine.storage.delete_menu_item(id).await? {
        return Err(ApiError::not_found(format!("menu item {id}")));
    }
    audit(&st, "menu.item.delete", &format!("menu_item:{id}"), json!({})).await;
    Ok(Json(json!({ "deleted": true })))
}

async fn list_rankings_admin(State(st): State<AdminState>) -> ApiResult {
    let defs = st.engine.storage.list_ranking_defs().await?;
    let mut out = Vec::new();
    for d in defs {
        let snapshot = st.engine.storage.get_ranking_snapshot(&d.key).await?;
        out.push(json!({ "def": d, "snapshot": snapshot }));
    }
    Ok(Json(json!({ "rankings": out })))
}

#[derive(Deserialize)]
struct RankingDefReq {
    key: String,
    title: String,
    metric: String,
    #[serde(default)]
    filter: Option<serde_json::Value>,
    #[serde(default)]
    limit_n: Option<i32>,
    #[serde(default = "default_true")]
    enabled: bool,
}

async fn upsert_ranking_def_admin(State(st): State<AdminState>, Json(body): Json<RankingDefReq>) -> ApiResult {
    let key = body.key.trim();
    if key.is_empty() || body.title.trim().is_empty() || body.metric.trim().is_empty() {
        return Err(ApiError::bad_request("key, title and metric are required"));
    }
    let saved = st
        .engine
        .storage
        .upsert_ranking_def(&RankingDef {
            key: key.to_string(),
            title: body.title.trim().to_string(),
            metric: body.metric.trim().to_string(),
            filter: body.filter.unwrap_or_else(|| json!({})),
            limit_n: body.limit_n.unwrap_or(20).clamp(1, 200),
            enabled: body.enabled,
        })
        .await?;
    audit(&st, "ranking.def.upsert", &format!("ranking:{}", saved.key), json!({ "metric": saved.metric })).await;
    Ok(Json(json!({ "def": saved })))
}

// ---------------------------------------------------------------------------
// 四榜算法重算（频道 / 群组 / 视频 / 新秀）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct RankingRecomputeSummary {
    pub recomputed: usize,
    pub entries_upserted: usize,
    pub entries_pruned: usize,
}

#[derive(Debug, Clone)]
struct RankCandidate {
    target: String,
    title: String,
    kind: String,
    score: f64,
    tie: (f64, f64, i64),
    snapshot: Value,
    meta: Value,
}

/// 四榜识别：先看显式 metric，再看四个种子 key（种子 metric 仍是 manual，但语义就是四榜算法）。
fn ranking_board_kind(def: &RankingDef) -> Option<&'static str> {
    match def.metric.as_str() {
        "channel" | "channel_score" => return Some("channel"),
        "group" | "group_score" => return Some("group"),
        "video" | "video_score" => return Some("video"),
        "newcomer" | "newcomer_score" => return Some("newcomer"),
        _ => {}
    }
    match def.key.as_str() {
        "channel" => Some("channel"),
        "group" => Some("group"),
        "video" => Some("video"),
        "newcomer" => Some("newcomer"),
        _ => None,
    }
}

fn peer_ranking_target(p: &TgPeer) -> String {
    p.username
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(|u| format!("@{}", u.trim_start_matches('@')))
        .unwrap_or_else(|| p.id.to_string())
}

fn peer_snapshot_value(
    p: &TgPeer,
    kind: &str,
    score: f64,
    first_indexed: Option<DateTime<Utc>>,
    activity_at: Option<DateTime<Utc>>,
) -> Value {
    let mut v = json!({
        "peer_id": p.id,
        "username": p.username,
        "title": p.title,
        "peer_type": p.peer_type,
        "kind": kind,
        "member_count": p.member_count,
        "online_count": p.online_count,
        "avg_views": p.avg_views,
        "quality_score": p.quality_score,
        "tgcred_score": p.tgcred_score,
        "score": score,
        "tier": p.tier,
        "grade": p.tier,
        "is_nsfw": p.is_nsfw,
    });
    if let Some(t) = first_indexed {
        v["first_indexed_at"] = json!(t.to_rfc3339());
    }
    if let Some(t) = activity_at {
        v["activity_at"] = json!(t.to_rfc3339());
    }
    v
}

fn video_snapshot_value(doc: &IndexedDocument, source: Option<&TgPeer>, score: f64) -> Value {
    let title = if doc.title.trim().is_empty() {
        doc.url.clone()
    } else {
        doc.title.clone()
    };
    json!({
        "doc_id": doc.doc_id,
        "peer_id": doc.peer_id,
        "source_peer_id": doc.peer_id,
        "username": source.and_then(|p| p.username.clone()),
        "title": title,
        "peer_type": "video",
        "member_count": source.map(|p| p.member_count).unwrap_or(0),
        "avg_views": doc.views,
        "views": doc.views,
        "forwards": doc.forwards,
        "quality_score": score,
        "score": score,
        "is_nsfw": doc.is_nsfw,
        "url": doc.url,
        "published_at": doc.published_at.to_rfc3339(),
        "source_peer_title": source.map(|p| p.title.clone()),
        "source_peer_username": source.and_then(|p| p.username.clone()),
    })
}

fn sort_rank_candidates(rows: &mut [RankCandidate]) {
    rows.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.tie.0.total_cmp(&a.tie.0))
            .then(b.tie.1.total_cmp(&a.tie.1))
            .then(b.tie.2.cmp(&a.tie.2))
            .then(a.target.cmp(&b.target))
    });
}

/// 把算法候选同步进 `ranking_entries`：升级已有算法条目、创建缺失条目、清理过期的非 hidden 算法条目。
/// 人工条目（meta.source 不是 algorithm）保持原样，人工优先。
async fn sync_algorithm_entries(
    st: &AdminState,
    def_key: &str,
    top: &[&RankCandidate],
    now: DateTime<Utc>,
) -> Result<(usize, usize)> {
    let existing = st.engine.storage.list_ranking_entries(def_key).await.unwrap_or_default();
    let top_targets: HashSet<&str> = top.iter().map(|c| c.target.as_str()).collect();
    let mut upserted = 0usize;
    for c in top {
        let current = existing.iter().find(|e| e.target == c.target);
        if let Some(e) = current {
            let source = e.meta.get("source").and_then(Value::as_str).unwrap_or("manual");
            if source != "algorithm" {
                continue;
            }
            let mut meta = c.meta.clone();
            if let (Some(dst), Some(src)) = (meta.as_object_mut(), e.meta.as_object()) {
                for (k, v) in src {
                    if !matches!(k.as_str(), "score" | "computed_at" | "dismissed" | "dismissed_at") {
                        dst.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                }
                dst.insert("source".to_string(), json!("algorithm"));
                dst.insert("score".to_string(), json!(c.score));
                dst.insert("computed_at".to_string(), json!(now.to_rfc3339()));
            }
            st.engine
                .storage
                .upsert_ranking_entry(&RankingEntry {
                    id: 0,
                    def_key: def_key.to_string(),
                    target: c.target.clone(),
                    title: c.title.clone(),
                    kind: c.kind.clone(),
                    sort: e.sort,
                    pinned: e.pinned,
                    hidden: e.hidden,
                    score: c.score,
                    meta,
                })
                .await?;
            upserted += 1;
        } else {
            let mut meta = c.meta.clone();
            if let Some(obj) = meta.as_object_mut() {
                obj.insert("source".to_string(), json!("algorithm"));
                obj.insert("score".to_string(), json!(c.score));
                obj.insert("computed_at".to_string(), json!(now.to_rfc3339()));
            }
            st.engine
                .storage
                .upsert_ranking_entry(&RankingEntry {
                    id: 0,
                    def_key: def_key.to_string(),
                    target: c.target.clone(),
                    title: c.title.clone(),
                    kind: c.kind.clone(),
                    sort: 0,
                    pinned: false,
                    hidden: false,
                    score: c.score,
                    meta,
                })
                .await?;
            upserted += 1;
        }
    }
    let mut pruned = 0usize;
    for e in &existing {
        let source = e.meta.get("source").and_then(Value::as_str).unwrap_or("manual");
        if source == "algorithm" && !e.hidden && !top_targets.contains(e.target.as_str()) {
            if st.engine.storage.delete_ranking_entry(e.id).await.unwrap_or(false) {
                pruned += 1;
            }
        }
    }
    Ok((upserted, pruned))
}

/// 公开快照按最终条目序列（pinned → 人工 sort → 算法 score）生成，保证三个端点看到同一顺序。
fn snapshot_from_entries(
    entries: &[RankingEntry],
    limit: usize,
    candidate_snapshots: &HashMap<String, Value>,
    peers_by_id: &HashMap<i64, &TgPeer>,
    peers_by_name: &HashMap<String, &TgPeer>,
) -> Value {
    let mut items: Vec<Value> = Vec::new();
    for e in entries.iter().filter(|e| !e.hidden).take(limit.max(1)) {
        let mut item = if let Some(s) = candidate_snapshots.get(&e.target) {
            s.clone()
        } else {
            let peer = e
                .meta
                .get("peer_id")
                .and_then(Value::as_i64)
                .and_then(|id| peers_by_id.get(&id).copied())
                .or_else(|| {
                    let name = e.target.trim().trim_start_matches('@').to_ascii_lowercase();
                    peers_by_name.get(&name).copied()
                });
            json!({
                "title": if e.title.trim().is_empty() { e.target.clone() } else { e.title.clone() },
                "username": peer.and_then(|p| p.username.clone()),
                "peer_type": e.kind,
                "member_count": peer.map(|p| p.member_count).unwrap_or(0),
                "online_count": peer.map(|p| p.online_count).unwrap_or(0),
                "avg_views": peer.map(|p| p.avg_views).unwrap_or(0.0),
                "quality_score": peer.map(|p| p.quality_score).unwrap_or(0.0),
                "tgcred_score": peer.map(|p| p.tgcred_score).unwrap_or(0.0),
                "score": e.score,
                "tier": peer.map(|p| p.tier.clone()).unwrap_or_else(|| "D".to_string()),
                "grade": peer.map(|p| p.tier.clone()).unwrap_or_else(|| "D".to_string()),
                "target": e.target,
                "peer_id": peer.map(|p| p.id),
                "is_nsfw": peer.map(|p| p.is_nsfw).unwrap_or(false),
                "activity_at": peer.and_then(|p| p.last_message_at).map(|t| t.to_rfc3339()),
            })
        };
        item["rank"] = json!(items.len() + 1);
        items.push(item);
    }
    Value::Array(items)
}

/// E 档新秀扶持期满（默认 30 天，读取 `ranking_weights.newcomer.window_days`）自动毕业为 D。
/// 与四榜重算共用定时任务；返回本次升级数量。
pub async fn expire_newcomer_tiers(st: &AdminState) -> Result<usize> {
    let weights = load_algorithm_weights(st).await;
    let days = weights
        .get("newcomer")
        .and_then(|v| v.get("window_days"))
        .and_then(Value::as_f64)
        .unwrap_or(30.0)
        .max(1.0);
    let cutoff = Utc::now() - chrono::Duration::seconds((days * 86400.0).round() as i64);
    let n = st.engine.storage.graduate_expired_newcomers(cutoff).await?;
    if n > 0 {
        audit(
            st,
            "peer.tier.graduate",
            "peers",
            json!({ "count": n, "window_days": days }),
        )
        .await;
    }
    Ok(n)
}

/// 计算四榜并写 `ranking_snapshots` 与 `ranking_entries`；同时兼容旧 metric 定义。
/// HTTP 手动重算与后台定时任务共用该入口（重算前先执行 E→D 新秀期满流转）。
pub async fn recompute_rankings(st: &AdminState) -> Result<RankingRecomputeSummary> {
    let _ = expire_newcomer_tiers(st).await;
    let now = Utc::now();
    let peers_all = st.engine.storage.list_all_peers().await?;
    let defs = st.engine.storage.list_ranking_defs().await?;
    let weights_json = load_algorithm_weights(st).await;
    let weights = ranking_weights_from_value(&weights_json);
    let stats = st.engine.storage.peer_content_stats().await.unwrap_or_default();
    let peer_ids: Vec<i64> = peers_all.iter().map(|p| p.id).collect();
    let window = if peer_ids.is_empty() {
        HashMap::new()
    } else {
        st.engine.storage.peer_window_stats(&peer_ids, 3).await.unwrap_or_default()
    };
    let peers_by_id: HashMap<i64, &TgPeer> = peers_all.iter().map(|p| (p.id, p)).collect();
    let mut peers_by_name: HashMap<String, &TgPeer> = HashMap::new();
    for p in &peers_all {
        if let Some(u) = p.username.as_deref() {
            let key = u.trim().trim_start_matches('@').to_ascii_lowercase();
            if !key.is_empty() {
                peers_by_name.entry(key).or_insert(p);
            }
        }
    }

    let mut channel_cands: Vec<RankCandidate> = Vec::new();
    let mut group_cands: Vec<RankCandidate> = Vec::new();
    let mut newcomer_cands: Vec<RankCandidate> = Vec::new();
    for p in &peers_all {
        let ps = stats.get(&p.id);
        let activity_at = ps.and_then(|s| s.last_post).or(p.last_message_at).unwrap_or(p.updated_at);
        let ch = rank_algo::evaluate_channel(p, ps, now, &weights);
        if ch.qualified {
            channel_cands.push(RankCandidate {
                target: peer_ranking_target(p),
                title: p.title.clone(),
                kind: "channel".to_string(),
                score: ch.score,
                tie: (p.tgcred_score, p.quality_score, p.member_count as i64),
                snapshot: peer_snapshot_value(p, "channel", ch.score, None, Some(activity_at)),
                meta: json!({ "peer_id": p.id }),
            });
        }
        let daily = window.get(&p.id).map(|w| w.posts as f64 / 3.0);
        let gr = rank_algo::evaluate_group(p, ps, daily, now, &weights);
        if gr.qualified {
            group_cands.push(RankCandidate {
                target: peer_ranking_target(p),
                title: p.title.clone(),
                kind: "group".to_string(),
                score: gr.score,
                tie: (p.online_count as f64, p.active_posters_ratio, p.member_count as i64),
                snapshot: peer_snapshot_value(p, "group", gr.score, None, Some(activity_at)),
                meta: json!({ "peer_id": p.id }),
            });
        }
        let e_since = p.tier_since;
        let nw = rank_algo::evaluate_newcomer(p, ps, now, &weights);
        if nw.qualified {
            let kind = if p.peer_type == "channel" { "channel" } else { "group" };
            newcomer_cands.push(RankCandidate {
                target: peer_ranking_target(p),
                title: p.title.clone(),
                kind: kind.to_string(),
                score: nw.score,
                tie: (
                    e_since.map(|t| t.timestamp() as f64).unwrap_or(0.0),
                    p.quality_score,
                    p.member_count as i64,
                ),
                snapshot: peer_snapshot_value(p, kind, nw.score, e_since, Some(activity_at)),
                meta: json!({ "peer_id": p.id, "tier_since": e_since.map(|t| t.to_rfc3339()) }),
            });
        }
    }
    sort_rank_candidates(&mut channel_cands);
    sort_rank_candidates(&mut group_cands);
    sort_rank_candidates(&mut newcomer_cands);

    // 视频候选：取最近 2000 条视频文档作为有界候选窗口（后续可换为 SQL 聚合）。
    const VIDEO_CANDIDATE_WINDOW: usize = 2000;
    let videos = st
        .engine
        .storage
        .list_documents_admin(&[DocKind::Video], VIDEO_CANDIDATE_WINDOW, 0)
        .await
        .unwrap_or_default();
    let mut video_cands: Vec<RankCandidate> = Vec::new();
    for d in &videos {
        let src = peers_by_id.get(&d.peer_id).copied();
        let src_q = src.map(|p| clamp01(sousou_algo::content_quality(p, stats.get(&p.id), now)));
        let ev = rank_algo::evaluate_video(d, src, src_q, &weights);
        if ev.qualified {
            let title = if d.title.trim().is_empty() {
                d.url.clone()
            } else {
                d.title.clone()
            };
            video_cands.push(RankCandidate {
                target: d.doc_id.clone(),
                title,
                kind: "video".to_string(),
                score: ev.score,
                tie: (d.views as f64, d.forwards as f64, d.clicks as i64),
                snapshot: video_snapshot_value(d, src, ev.score),
                meta: json!({ "doc_id": d.doc_id, "peer_id": d.peer_id, "url": d.url }),
            });
        }
    }
    sort_rank_candidates(&mut video_cands);

    let mut summary = RankingRecomputeSummary::default();
    for def in defs.iter().filter(|d| d.enabled) {
        let limit = def.limit_n.clamp(1, 200) as usize;
        let board = ranking_board_kind(def);
        let candidates: Option<&Vec<RankCandidate>> = match board {
            Some("channel") => Some(&channel_cands),
            Some("group") => Some(&group_cands),
            Some("video") => Some(&video_cands),
            Some("newcomer") => Some(&newcomer_cands),
            _ => None,
        };
        if let Some(cands) = candidates {
            let existing = st.engine.storage.list_ranking_entries(&def.key).await.unwrap_or_default();
            let dismissed: HashSet<String> = existing
                .iter()
                .filter(|e| e.hidden)
                .map(|e| e.target.clone())
                .collect();
            let eligible: Vec<&RankCandidate> = cands
                .iter()
                .filter(|c| !dismissed.contains(&c.target))
                .take(limit)
                .collect();
            let (upserted, pruned) = sync_algorithm_entries(st, &def.key, &eligible, now).await?;
            summary.entries_upserted += upserted;
            summary.entries_pruned += pruned;
            let candidate_snapshots: HashMap<String, Value> = eligible
                .iter()
                .map(|c| (c.target.clone(), c.snapshot.clone()))
                .collect();
            let entries = st.engine.storage.list_ranking_entries(&def.key).await.unwrap_or_default();
            let snapshot = snapshot_from_entries(
                &entries,
                limit,
                &candidate_snapshots,
                &peers_by_id,
                &peers_by_name,
            );
            st.engine.storage.save_ranking_snapshot(&def.key, &snapshot).await?;
            summary.recomputed += 1;
            continue;
        }

        // 旧 metric 兼容：保持原有确定性排序（most_active / hot_updating / 默认质量+TGCred）。
        let branch = def.filter.get("branch").and_then(|v| v.as_str()).unwrap_or("all");
        let branch_of = |p: &TgPeer| -> &'static str {
            match p.peer_type.as_str() {
                "group" | "forum" => "group",
                "bot" => "bot",
                _ => "channel",
            }
        };
        let mut rows: Vec<&TgPeer> = peers_all
            .iter()
            .filter(|p| branch == "all" || branch_of(p) == branch)
            .filter(|p| p.status == "active")
            .collect();
        match def.metric.as_str() {
            "most_active" => rows.sort_by(|a, b| {
                (b.online_count, b.avg_views.round() as i64, b.member_count)
                    .cmp(&(a.online_count, a.avg_views.round() as i64, a.member_count))
            }),
            "hot_updating" => rows.sort_by(|a, b| {
                (b.avg_views.round() as i64, b.member_count)
                    .cmp(&(a.avg_views.round() as i64, a.member_count))
            }),
            _ => rows.sort_by(|a, b| {
                let sa = a.quality_score * 0.5 + a.tgcred_score * 0.5;
                let sb = b.quality_score * 0.5 + b.tgcred_score * 0.5;
                sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
            }),
        }
        rows.truncate(limit);
        let items: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(i, p)| {
                json!({
                    "rank": i + 1,
                    "peer_id": p.id,
                    "username": p.username,
                    "title": p.title,
                    "peer_type": p.peer_type,
                    "member_count": p.member_count,
                    "online_count": p.online_count,
                    "avg_views": p.avg_views,
                    "quality_score": p.quality_score,
                    "tgcred_score": p.tgcred_score,
                })
            })
            .collect();
        st.engine.storage.save_ranking_snapshot(&def.key, &Value::Array(items)).await?;
        summary.recomputed += 1;
    }
    Ok(summary)
}

async fn recompute_rankings_admin(State(st): State<AdminState>) -> ApiResult {
    let summary = recompute_rankings(&st).await?;
    audit(
        &st,
        "ranking.recompute",
        "rankings",
        json!({
            "recomputed": summary.recomputed,
            "entries_upserted": summary.entries_upserted,
            "entries_pruned": summary.entries_pruned,
        }),
    )
    .await;
    Ok(Json(json!({
        "recomputed": summary.recomputed,
        "entries_upserted": summary.entries_upserted,
        "entries_pruned": summary.entries_pruned,
    })))
}
/// Public: menu configuration (bot / web / mini-app).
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
                "aggregation_state": t.aggregation_state,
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


// ----------------------------------------------------------------------------
// 热搜词统计 (from search_logs, on demand — no scheduled task)
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct HotKeywordsQuery {
    /// 时间窗：today | 3d | 7d | month | 3m；缺省为 3d（近三天）。
    pub window: Option<String>,
    /// 兼容旧参数 `?days=N`。
    pub days: Option<i64>,
    pub limit: Option<usize>,
}

/// 热搜词统计（按请求实时算，不进定时任务）：
/// 支持今天 / 近三天 / 近七天 / 近一月 / 近三月 五个时间窗，
/// 并与上一时间窗对比输出趋势标记（new/up/hot），供 Bot 与 Miniapp 共用。
pub async fn public_hot_keywords(
    State(st): State<AdminState>,
    Query(q): Query<HotKeywordsQuery>,
) -> ApiResult {
    let window = q
        .window
        .as_deref()
        .and_then(HotWindow::from_code)
        .or_else(|| q.days.map(HotWindow::from_legacy_days))
        .unwrap_or(HotWindow::DEFAULT);
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let data = sousou_bot::queries::hot_keywords(&st.engine, window, limit).await;
    let total = data.total;
    let keywords: Vec<serde_json::Value> = data
        .keywords
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            json!({
                "rank": i + 1,
                "keyword": r.keyword,
                "count": r.count,
                "trend": r.trend,
                "adult": r.adult,
            })
        })
        .collect();
    let windows: Vec<serde_json::Value> = HotWindow::ALL
        .iter()
        .map(|w| json!({ "code": w.code(), "label": w.label() }))
        .collect();
    Ok(Json(json!({
        "window": window.code(),
        "label": window.label(),
        "days": window.days_span(),
        "total": total,
        "windows": windows,
        "keywords": keywords,
    })))
}

#[derive(Deserialize)]
pub struct DiscoverCategoriesQuery {
    pub window: Option<String>,
    pub limit: Option<usize>,
}

/// 发现页分类 = 已启用分类 + 实际命中该分类内容的搜索关键词（按时间窗搜索次数降序）。
pub async fn public_discover_categories(
    State(st): State<AdminState>,
    Query(q): Query<DiscoverCategoriesQuery>,
) -> ApiResult {
    let window = q
        .window
        .as_deref()
        .and_then(HotWindow::from_code)
        .unwrap_or(HotWindow::DEFAULT);
    let per_category = q.limit.unwrap_or(8).clamp(1, 12);
    let data = sousou_bot::queries::discover_categories(&st.engine, window, per_category).await;
    let total = data.total;
    let categories_json: Vec<serde_json::Value> = data
        .categories
        .into_iter()
        .map(|c| {
            json!({
                "emoji": c.emoji,
                "name": c.name,
                "total": c.total,
                "keywords": c
                    .keywords
                    .into_iter()
                    .map(|(k, n)| json!({ "keyword": k, "count": n }))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    let new_hot: Vec<serde_json::Value> = data
        .unmatched
        .into_iter()
        .take(per_category)
        .map(|(k, n)| json!({ "keyword": k, "count": n }))
        .collect();
    Ok(Json(json!({
        "window": window.code(),
        "label": window.label(),
        "total": total,
        "categories": categories_json,
        "new_hot": new_hot,
    })))
}

// ---------------------------------------------------------------------------
// 热搜管理（后台）：内容分类 CRUD/排序 + 热搜词命中分类/状态/排序
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct HotCategoryReq {
    pub slug: Option<String>,
    pub emoji: Option<String>,
    pub name: String,
    #[serde(default)]
    pub keywords: Option<Vec<String>>,
    pub sort: Option<i32>,
    pub enabled: Option<bool>,
}

/// 能力目录 JSON（唯一来源：sousou_bot::capabilities::CAPABILITIES + arg_spec）。
fn capability_catalog_json() -> Vec<Value> {
    use sousou_bot::capabilities::{arg_spec, CapabilityArgSpec, CapabilityStatus, CAPABILITIES};
    CAPABILITIES
        .iter()
        .map(|c| {
            let args = match arg_spec(c.id) {
                Some(CapabilityArgSpec::Select(options)) => json!({
                    "kind": "select",
                    "options": options.iter().map(|o| json!({ "value": o.value, "label": o.label })).collect::<Vec<_>>(),
                }),
                Some(CapabilityArgSpec::Text(placeholder)) => json!({
                    "kind": "text",
                    "placeholder": placeholder,
                }),
                None => Value::Null,
            };
            json!({
                "id": c.id,
                "title": c.title,
                "group": c.group,
                "status": match c.status {
                    CapabilityStatus::Ready => "ready",
                    CapabilityStatus::Planned => "planned",
                },
                "surfaces": c.surfaces.iter().map(|s| match s {
                    sousou_bot::capabilities::Surface::Telegram => "telegram",
                    sousou_bot::capabilities::Surface::MiniApp => "miniapp",
                    sousou_bot::capabilities::Surface::Orchestrator => "orchestrator",
                }).collect::<Vec<_>>(),
                "miniapp": match c.miniapp {
                    sousou_bot::capabilities::MiniappPolicy::Frozen => "frozen",
                    sousou_bot::capabilities::MiniappPolicy::Rebuilt => "rebuilt",
                    sousou_bot::capabilities::MiniappPolicy::Absent => "absent",
                },
                "args": args,
            })
        })
        .collect()
}

pub async fn admin_list_capabilities() -> ApiResult {
    Ok(Json(json!({ "capabilities": capability_catalog_json() })))
}

/// 编排页唯一 schema：能力（含参数规格）、内置页面、榜单、快捷动作、特殊页。
/// 后台 JS 不再硬编码这些清单，所有选项都来自这里。
pub async fn admin_orchestration_schema(State(st): State<AdminState>) -> ApiResult {
    let builtin_pages: Vec<Value> = sousou_bot::pages::BUILTIN_PAGES
        .iter()
        .map(|p| {
            json!({
                "key": p.key,
                "title": p.title,
                "group": p.group,
                "description": p.description,
                "admin_route": p.admin_route,
            })
        })
        .collect();
    let defs = st.engine.storage.list_ranking_defs().await.unwrap_or_default();
    let boards: Vec<Value> = sousou_bot::pages::ordered_ranking_defs(&defs)
        .into_iter()
        .map(|d| json!({ "key": d.key, "title": d.title }))
        .collect();
    let brand = sousou_bot::brand::load(&st.engine).await;
    Ok(Json(json!({
        "capabilities": capability_catalog_json(),
        "builtin_pages": builtin_pages,
        "boards": boards,
        "actions": [
            { "id": "add_to_group", "title": "添加到群组", "description": "打开 Telegram 加群选择器（startgroup 深链）" },
            { "id": "add_to_channel", "title": "添加到频道", "description": "打开 Telegram 加频道选择器（startchannel 深链）" },
        ],
        "special_kinds": [
            { "kind": "hot_keywords", "title": "热搜榜（内置）", "description": "按时间窗展示热搜词，点击直接搜索" },
            { "kind": "category_list", "title": "发现更多（内置）", "description": "顶部推荐位 + 内容分类来自「热搜管理 → 内容分类」" },
            { "kind": "ranking_index", "title": "群频道榜（内置）", "description": "四榜总览，由「榜单管理」与算法快照驱动" },
        ],
        "kinds": [
            { "id": "submenu", "title": "自定义子菜单", "description": "显示正文 + 子节点按钮" },
            { "id": "capability", "title": "能力动作", "description": "直接调用统一能力目录（a: 回调）" },
            { "id": "builtin", "title": "内置页面", "description": "由 Bot 实时渲染的内置动态页" },
            { "id": "ranking_board", "title": "指定榜单", "description": "直达四榜中的某一个榜单" },
            { "id": "action", "title": "快捷动作", "description": "加群/加频道等深链动作" },
            { "id": "hot_keywords", "title": "热搜榜（内置）", "description": "热搜时间窗与热词按钮" },
            { "id": "category_list", "title": "发现更多（内置）", "description": "顶部推荐位与内容分类聚类视图" },
            { "id": "ranking_index", "title": "排行榜总览（内置）", "description": "四榜总览" },
            { "id": "page", "title": "旧版帮助页（兼容）", "description": "迁移期保留" },
        ],
        "click_modes": [
            { "id": "inline", "title": "内联变化", "description": "编辑当前消息（Telegram editMessageText）" },
            { "id": "new_message", "title": "下条打开", "description": "发送一条新消息" },
            { "id": "url", "title": "打开链接", "description": "直接打开 URL / WebApp" },
        ],
        "body_vars": {
            "config": sousou_bot::body_vars::CONFIG_VARS,
            "dynamic": sousou_bot::body_vars::DYNAMIC_VARS,
        },
        "body_templates": sousou_bot::body_vars::all_templates(),
        "brand": brand,
        "menu_button_text": brand.menu_button_text(),
        "bot_username": st.config.bot_endpoints.first().map(|b| b.username.clone()),
        "input_field_placeholder": sousou_bot::handlers::INPUT_FIELD_PLACEHOLDER,
        "reply_keyboard": sousou_bot::handlers::REPLY_KEYBOARD
            .iter()
            .map(|(_, label, capability)| json!({ "label": label, "capability": capability }))
            .collect::<Vec<_>>(),
        "commands": sousou_bot::commands::COMMANDS
            .iter()
            .map(|c| json!({
                "name": c.name,
                "description": c.description,
                "scope": match c.scope {
                    sousou_bot::commands::CommandScope::Private => "private",
                    sousou_bot::commands::CommandScope::GroupMember => "group_member",
                    sousou_bot::commands::CommandScope::GroupAdmin => "group_admin",
                },
                "capability": c.capability,
                "published": c.published,
            }))
            .collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct BotSimulateReq {
    pub text: String,
    #[serde(default)]
    pub uid: Option<i64>,
    #[serde(default)]
    pub name: Option<String>,
    /// 可选：真实搜索回调 `s:...`，用于编排预览里实时切换搜索结果页。
    #[serde(default)]
    pub callback: Option<String>,
}

/// 编排页手机模拟器：调用与线上 Bot 相同的渲染/搜索函数处理一条命令或关键词消息（只读无副作用）。
pub async fn admin_bot_simulate(
    State(st): State<AdminState>,
    Json(req): Json<BotSimulateReq>,
) -> ApiResult {
    let username = st
        .config
        .bot_endpoints
        .first()
        .map(|b| b.username.clone())
        .unwrap_or_else(|| "sousou_bot".to_string());
    let uid = req.uid.unwrap_or(0);
    let name = req
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "超级管理员".to_string());
    let page = match req.callback.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(callback) => {
            sousou_bot::handlers::simulate_bot_search_callback(
                st.engine.clone(),
                st.payment.clone(),
                &username,
                st.config.public_base_url.clone(),
                uid,
                &req.text,
                callback,
            )
            .await
        }
        None => {
            sousou_bot::handlers::simulate_bot_message(
                st.engine.clone(),
                st.payment.clone(),
                &username,
                st.config.public_base_url.clone(),
                uid,
                &name,
                &req.text,
            )
            .await
        }
    };
    Ok(Json(json!({ "page": page })))
}

pub async fn admin_get_brand(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_bot::brand::load(&st.engine).await;
    Ok(Json(json!({ "brand": brand })))
}

#[derive(Deserialize)]
pub struct BrandSettingsReq {
    pub name: Option<String>,
    pub latin: Option<String>,
    pub official_channel: Option<String>,
    pub backup_bot: Option<String>,
    pub menu_button: Option<String>,
}

/// 系统设置：品牌变量（品牌名 / 英文名 / 官方频道 / 备用号）。
pub async fn admin_set_brand(
    State(st): State<AdminState>,
    Json(req): Json<BrandSettingsReq>,
) -> ApiResult {
    let pairs = [
        (sousou_bot::brand::KEY_BRAND_NAME, req.name),
        (sousou_bot::brand::KEY_BRAND_LATIN, req.latin),
        (sousou_bot::brand::KEY_BRAND_CHANNEL, req.official_channel),
        (sousou_bot::brand::KEY_BRAND_BACKUP, req.backup_bot),
        (sousou_bot::brand::KEY_BRAND_MENU_BUTTON, req.menu_button),
    ];
    for (key, value) in pairs {
        if let Some(v) = value {
            let v = v.trim().to_string();
            // 留空即恢复默认值（存 null，读取时回退 Brand::default）。
            let stored = if v.is_empty() { json!(null) } else { json!(v) };
            st.engine.storage.put_setting(key, &stored).await?;
        }
    }
    let brand = sousou_bot::brand::load(&st.engine).await;
    Ok(Json(json!({ "ok": true, "brand": brand })))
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

// ----------------------------------------------------------------------------
// BOT管理：系统级多 BOT（后台手动添加）+ 用户克隆 BOT（系统 BOT 对话创建）
// 列表列名为「受益人」：系统级=品牌名；用户克隆=克隆用户（渠道收益分成归其所有）
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct BindBotReq {
    pub token: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Deserialize)]
pub struct BotNameReq {
    pub name: String,
}

#[derive(Deserialize)]
pub struct BotActiveReq {
    pub active: bool,
}

fn bot_instance_json(
    i: &BotInstance,
    brand: &sousou_bot::brand::Brand,
    active_users: i64,
    last_active_at: Option<DateTime<Utc>>,
) -> Value {
    let is_user = i.owner_tg_uid.is_some();
    let beneficiary = if is_user {
        format!("用户 {}", i.owner_tg_uid.unwrap_or(0))
    } else {
        brand.name.clone()
    };
    json!({
        "bot_username": i.bot_username,
        "bot_id": i.bot_id,
        "owner_tg_uid": i.owner_tg_uid,
        "kind": if is_user { "user" } else { "system" },
        "managed_by": "db",
        "beneficiary": beneficiary,
        "bot_name": i.bot_name,
        "token_masked": i.token_masked,
        "profile_mode": i.profile_mode.as_str(),
        "is_active": i.is_active,
        "profile_aligned": i.profile_aligned,
        "profile_drift": i.profile_drift,
        "revenue_enabled": i.revenue_enabled,
        "last_profile_check_at": i.last_profile_check_at,
        "last_seen_at": i.last_seen_at,
        "last_active_at": last_active_at,
        "active_users": active_users,
        "created_at": i.created_at,
        "updated_at": i.updated_at,
        "can_edit": true,
    })
}

fn env_bot_json(
    ep: &BotEndpointConfig,
    brand: &sousou_bot::brand::Brand,
    active_users: i64,
    last_active_at: Option<DateTime<Utc>>,
) -> Value {
    json!({
        "bot_username": ep.username,
        "bot_id": Value::Null,
        "owner_tg_uid": Value::Null,
        "kind": "system",
        "managed_by": "env",
        "beneficiary": brand.name,
        "bot_name": "",
        "token_masked": "环境变量",
        "profile_mode": ep.profile_mode.as_str(),
        "is_active": true,
        "profile_aligned": true,
        "profile_drift": [],
        "revenue_enabled": true,
        "last_profile_check_at": Value::Null,
        "last_seen_at": Value::Null,
        "last_active_at": last_active_at,
        "active_users": active_users,
        "created_at": Value::Null,
        "updated_at": Value::Null,
        "can_edit": false,
    })
}

fn sub_bot_policy_json(brand: &sousou_bot::brand::Brand) -> Value {
    json!({
        "brand": { "name": brand.name, "latin": brand.latin },
        "name_keywords": [brand.name, brand.latin],
        "default_name": sousou_bot::profile::default_sub_bot_name(brand),
        "max_per_user": sousou_bot::profile::MAX_SUB_BOTS_PER_USER,
        "token_encryption_configured": std::env::var(sousou_bot::token_crypto::TOKEN_ENC_KEY_ENV)
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false),
    })
}

fn bind_error_to_api(e: sousou_bot::sub_bot::BindBotError) -> ApiError {
    use sousou_bot::sub_bot::BindBotError;
    match e {
        BindBotError::InvalidToken(m) | BindBotError::InvalidName(m) => ApiError::bad_request(m),
        BindBotError::Encryption(m) => ApiError::new(StatusCode::SERVICE_UNAVAILABLE, m),
        BindBotError::Conflict(m) | BindBotError::QuotaExceeded(m) => {
            ApiError::new(StatusCode::CONFLICT, m)
        }
        BindBotError::ProfileSync(m) => {
            ApiError::new(StatusCode::BAD_GATEWAY, format!("同步 Telegram 资料失败：{m}"))
        }
        BindBotError::Storage(m) => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, m),
    }
}

async fn owned_sub_bot(
    st: &AdminState,
    username: &str,
    owner_uid: Option<i64>,
) -> std::result::Result<BotInstance, ApiError> {
    let inst = st
        .engine
        .storage
        .get_bot_instance(username)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("bot @{username}")))?;
    if let Some(uid) = owner_uid {
        if inst.owner_tg_uid != Some(uid) {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "not your bot"));
        }
    }
    Ok(inst)
}

/// 更新实例名称并立即向 Telegram 推送新资料；推送失败时保留已保存名称但标记未对齐。
async fn rename_sub_bot_instance(
    st: &AdminState,
    inst: &BotInstance,
    raw_name: &str,
) -> std::result::Result<BotInstance, ApiError> {
    let brand = sousou_bot::brand::load(&st.engine).await;
    let name = sousou_bot::profile::validate_sub_bot_name(raw_name, &brand)
        .map_err(ApiError::bad_request)?;
    let mut next = inst.clone();
    next.bot_name = name.clone();
    next.updated_at = Utc::now();
    let saved = st.engine.storage.upsert_bot_instance(&next).await?;
    let token = sousou_bot::token_crypto::decrypt_token(&saved.token_cipher)
        .map_err(|e| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, e))?;
    let global_profile = sousou_bot::profile::load(&st.engine, &brand).await;
    let resolved = sousou_bot::profile::named_profile(&global_profile, &brand, &name);
    match sousou_bot::profile::push_to_token(&token, &resolved).await {
        Ok(()) => {
            let _ = st
                .engine
                .storage
                .set_bot_instance_profile_state(&saved.bot_username, true, &[], true)
                .await;
            Ok(st
                .engine
                .storage
                .get_bot_instance(&saved.bot_username)
                .await?
                .unwrap_or(saved))
        }
        Err(e) => {
            let _ = st
                .engine
                .storage
                .set_bot_instance_profile_state(&saved.bot_username, false, &[], false)
                .await;
            Err(ApiError::new(
                StatusCode::BAD_GATEWAY,
                format!("名称已保存，但同步 Telegram 资料失败：{e}"),
            ))
        }
    }
}

#[derive(Deserialize, Default)]
pub struct BotInstancesQuery {
    pub channel: Option<String>,
    pub beneficiary: Option<String>,
    pub status: Option<String>,
    pub q: Option<String>,
}

fn bot_active_count(map: &HashMap<String, i64>, username: &str) -> i64 {
    map.get(&username.trim().trim_start_matches('@').to_ascii_lowercase())
        .copied()
        .unwrap_or(0)
}

async fn admin_list_bot_instances(
    State(st): State<AdminState>,
    Query(query): Query<BotInstancesQuery>,
) -> ApiResult {
    let brand = sousou_bot::brand::load(&st.engine).await;
    // 活跃用户 = 近 7 天在该 BOT 渠道有搜索任务的去重用户数（搜索任务台账）。
    let active = st
        .engine
        .storage
        .bot_active_user_counts(7)
        .await
        .unwrap_or_default();
    let last_tasks = st
        .engine
        .storage
        .bot_last_activity_times()
        .await
        .unwrap_or_default();
    let last_task_for = |uname: &str| {
        last_tasks
            .get(&uname.trim().trim_start_matches('@').to_ascii_lowercase())
            .copied()
    };
    let instances = st.engine.storage.list_bot_instances().await?;
    let mut all_rows: Vec<Value> = st
        .config
        .bot_endpoints
        .iter()
        .map(|ep| {
            env_bot_json(
                ep,
                &brand,
                bot_active_count(&active, &ep.username),
                last_task_for(&ep.username),
            )
        })
        .collect();
    all_rows.extend(instances.iter().map(|i| {
        let last_active = match (i.last_seen_at, last_task_for(&i.bot_username)) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        bot_instance_json(
            i,
            &brand,
            bot_active_count(&active, &i.bot_username),
            last_active,
        )
    }));

    // 选项基于过滤前的全量列表，便于用户切换筛选条件。
    let mut channels: Vec<String> = Vec::new();
    for row in &all_rows {
        if let Some(u) = row.get("bot_username").and_then(Value::as_str) {
            if !u.trim().is_empty()
                && !channels.iter().any(|c| c.eq_ignore_ascii_case(u))
            {
                channels.push(u.to_string());
            }
        }
    }
    let mut beneficiaries: Vec<(String, String)> = Vec::new();
    let has_system = all_rows.iter().any(|r| r.get("owner_tg_uid").is_none_or(Value::is_null));
    if has_system {
        beneficiaries.push(("system".to_string(), brand.name.clone()));
    }
    let mut seen_users = std::collections::HashSet::new();
    for inst in &instances {
        if let Some(uid) = inst.owner_tg_uid {
            if seen_users.insert(uid) {
                beneficiaries.push((format!("user:{uid}"), format!("用户 {uid}")));
            }
        }
    }

    let channel_filter = query
        .channel
        .as_deref()
        .map(|v| v.trim().trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let beneficiary_filter = query
        .beneficiary
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .map(str::to_string);
    let status_filter = query
        .status
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let needle = query
        .q
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty());

    let rows: Vec<Value> = all_rows
        .into_iter()
        .filter(|row| {
            if let Some(ch) = channel_filter.as_deref() {
                let u = row
                    .get("bot_username")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim_start_matches('@')
                    .to_ascii_lowercase();
                if u != ch {
                    return false;
                }
            }
            if let Some(b) = beneficiary_filter.as_deref() {
                let owner = row.get("owner_tg_uid").and_then(Value::as_i64);
                if b == "system" || b == "brand" {
                    if owner.is_some() {
                        return false;
                    }
                } else if let Some(uid) = b.strip_prefix("user:").and_then(|v| v.parse::<i64>().ok()) {
                    if owner != Some(uid) {
                        return false;
                    }
                } else if b.parse::<i64>().ok() != owner {
                    return false;
                }
            }
            if let Some(stf) = status_filter.as_deref() {
                match stf {
                    "active" if !row.get("is_active").and_then(Value::as_bool).unwrap_or(false) => return false,
                    "inactive" | "paused" if row.get("is_active").and_then(Value::as_bool).unwrap_or(false) => return false,
                    _ => {}
                }
            }
            if let Some(nd) = needle.as_deref() {
                let hay = format!(
                    "{} {} {} {} {}",
                    row.get("bot_name").and_then(Value::as_str).unwrap_or(""),
                    row.get("bot_username").and_then(Value::as_str).unwrap_or(""),
                    row.get("bot_id").and_then(Value::as_i64).unwrap_or(0),
                    row.get("beneficiary").and_then(Value::as_str).unwrap_or(""),
                    row.get("owner_tg_uid").and_then(Value::as_i64).unwrap_or(0),
                )
                .to_ascii_lowercase();
                if !hay.contains(nd) {
                    return false;
                }
            }
            true
        })
        .collect();

    let mut out = sub_bot_policy_json(&brand);
    if let Some(obj) = out.as_object_mut() {
        obj.insert("instances".to_string(), Value::Array(rows));
        obj.insert("channels".to_string(), json!(channels));
        obj.insert("beneficiaries".to_string(), json!(beneficiaries));
        obj.insert("active_user_window_days".to_string(), json!(7));
    }
    Ok(Json(out))
}

/// 后台「添加BOT」：只添加/更新系统级多 BOT，受益人为品牌名。
async fn admin_bind_bot_instance(
    State(st): State<AdminState>,
    Json(req): Json<BindBotReq>,
) -> ApiResult {
    let system_usernames: Vec<String> = st
        .config
        .bot_endpoints
        .iter()
        .map(|b| b.username.clone())
        .collect();
    let inst = sousou_bot::sub_bot::bind_bot_instance(
        &st.engine,
        sousou_bot::sub_bot::BindScope::System,
        &req.token,
        req.name.as_deref(),
        None,
        &system_usernames,
    )
    .await
    .map_err(bind_error_to_api)?;
    let brand = sousou_bot::brand::load(&st.engine).await;
    audit(
        &st,
        "bot_instance.bind_system",
        &format!("bot:{}", inst.bot_username),
        json!({ "name": inst.bot_name, "beneficiary": brand.name }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "instance": bot_instance_json(&inst, &brand, 0, None) })))
}

async fn admin_rename_bot_instance(
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Json(req): Json<BotNameReq>,
) -> ApiResult {
    let inst = owned_sub_bot(&st, &username, None).await?;
    let updated = rename_sub_bot_instance(&st, &inst, &req.name).await?;
    let brand = sousou_bot::brand::load(&st.engine).await;
    audit(
        &st,
        "bot_instance.rename",
        &format!("bot:{}", updated.bot_username),
        json!({ "name": updated.bot_name }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "instance": bot_instance_json(&updated, &brand, 0, None) })))
}

async fn admin_set_bot_instance_active(
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Json(req): Json<BotActiveReq>,
) -> ApiResult {
    let _ = owned_sub_bot(&st, &username, None).await?;
    let updated = st
        .engine
        .storage
        .set_bot_instance_active(&username, req.active)
        .await?;
    if !updated {
        return Err(ApiError::not_found(format!("bot @{username}")));
    }
    audit(
        &st,
        "bot_instance.active",
        &format!("bot:{username}"),
        json!({ "active": req.active }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "active": req.active })))
}

async fn admin_delete_bot_instance(
    State(st): State<AdminState>,
    Path(username): Path<String>,
) -> ApiResult {
    let inst = owned_sub_bot(&st, &username, None).await?;
    let deleted = st.engine.storage.delete_bot_instance(&inst.bot_username).await?;
    if !deleted {
        return Err(ApiError::not_found(format!("bot @{username}")));
    }
    audit(
        &st,
        "bot_instance.delete",
        &format!("bot:{}", inst.bot_username),
        json!({ "owner_tg_uid": inst.owner_tg_uid }),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

async fn admin_sync_bot_instance_profile(
    State(st): State<AdminState>,
    Path(username): Path<String>,
) -> ApiResult {
    let inst = owned_sub_bot(&st, &username, None).await?;
    let brand = sousou_bot::brand::load(&st.engine).await;
    let name = sousou_bot::profile::validate_sub_bot_name(&inst.bot_name, &brand)
        .map_err(ApiError::bad_request)?;
    let token = sousou_bot::token_crypto::decrypt_token(&inst.token_cipher)
        .map_err(|e| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, e))?;
    let global_profile = sousou_bot::profile::load(&st.engine, &brand).await;
    let resolved = sousou_bot::profile::named_profile(&global_profile, &brand, &name);
    if let Err(e) = sousou_bot::profile::push_to_token(&token, &resolved).await {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            format!("同步 Telegram 资料失败：{e}"),
        ));
    }
    if inst.owner_tg_uid.is_none() {
        if let Err(e) = sousou_bot::managed_bots::enable_management_mode(&token).await {
            tracing::warn!("enable Bot Management Mode failed for @{}: {e}", inst.bot_username);
        }
    }
    st.engine
        .storage
        .set_bot_instance_profile_state(&inst.bot_username, true, &[], true)
        .await?;
    let updated = st
        .engine
        .storage
        .get_bot_instance(&inst.bot_username)
        .await?
        .unwrap_or(inst);
    Ok(Json(json!({ "ok": true, "instance": bot_instance_json(&updated, &brand, 0, None) })))
}

// ---- MiniApp「我的 → 我的机器人」：只读列表 + 改名/启停/解绑（Token 绑定只在 Bot 对话内） ----

pub async fn webapp_list_bots(headers: HeaderMap, State(st): State<AdminState>) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let brand = sousou_bot::brand::load(&st.engine).await;
    let instances = st.engine.storage.list_bot_instances().await?;
    let mine: Vec<&BotInstance> = instances
        .iter()
        .filter(|i| i.owner_tg_uid == Some(session.uid))
        .collect();
    let mut out = sub_bot_policy_json(&brand);
    if let Some(obj) = out.as_object_mut() {
        obj.insert(
            "bots".to_string(),
            Value::Array(mine.iter().map(|i| bot_instance_json(i, &brand, 0, i.last_seen_at)).collect()),
        );
    }
    Ok(Json(out))
}

pub async fn webapp_rename_bot(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Json(req): Json<BotNameReq>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let inst = owned_sub_bot(&st, &username, Some(session.uid)).await?;
    let updated = rename_sub_bot_instance(&st, &inst, &req.name).await?;
    let brand = sousou_bot::brand::load(&st.engine).await;
    Ok(Json(json!({ "ok": true, "instance": bot_instance_json(&updated, &brand, 0, None) })))
}

pub async fn webapp_set_bot_active(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Json(req): Json<BotActiveReq>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let inst = owned_sub_bot(&st, &username, Some(session.uid)).await?;
    let updated = st
        .engine
        .storage
        .set_bot_instance_active(&inst.bot_username, req.active)
        .await?;
    if !updated {
        return Err(ApiError::not_found(format!("bot @{username}")));
    }
    Ok(Json(json!({ "ok": true, "active": req.active })))
}

pub async fn webapp_delete_bot(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Path(username): Path<String>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let inst = owned_sub_bot(&st, &username, Some(session.uid)).await?;
    let deleted = st.engine.storage.delete_bot_instance(&inst.bot_username).await?;
    if !deleted {
        return Err(ApiError::not_found(format!("bot @{username}")));
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct BotProfileReq {
    pub name: Option<String>,
    pub short_description: Option<String>,
    pub description: Option<String>,
}

/// Bot 资料页配置（Bot API: setMyName / setMyShortDescription / setMyDescription）。
/// 与未来用户克隆 Bot 共用同一份 `sousou_bot::profile::BotProfile` 契约。
pub async fn admin_get_bot_profile(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_bot::brand::load(&st.engine).await;
    let profile = sousou_bot::profile::load(&st.engine, &brand).await;
    let resolved = profile.resolved(&brand);
    let username = st
        .config
        .bot_endpoints
        .first()
        .map(|b| b.username.clone())
        .unwrap_or_default();
    Ok(Json(json!({
        "profile": profile,
        "resolved": resolved,
        "defaults": sousou_bot::profile::BotProfile::default(),
        "limits": {
            "name": sousou_bot::profile::NAME_MAX_CHARS,
            "short_description": sousou_bot::profile::SHORT_DESCRIPTION_MAX_CHARS,
            "description": sousou_bot::profile::DESCRIPTION_MAX_CHARS,
        },
        "username": username,
        "menu_button": brand.menu_button_text(),
        "sub_bot": sub_bot_policy_json(&brand),
    })))
}

pub async fn admin_set_bot_profile(
    State(st): State<AdminState>,
    Json(req): Json<BotProfileReq>,
) -> ApiResult {
    let pairs = [
        (sousou_bot::profile::KEY_PROFILE_NAME, req.name),
        (sousou_bot::profile::KEY_PROFILE_SHORT_DESCRIPTION, req.short_description),
        (sousou_bot::profile::KEY_PROFILE_DESCRIPTION, req.description),
    ];
    for (key, value) in pairs {
        if let Some(v) = value {
            let v = v.trim().to_string();
            let stored = if v.is_empty() { json!(null) } else { json!(v) };
            st.engine.storage.put_setting(key, &stored).await?;
        }
    }
    let brand = sousou_bot::brand::load(&st.engine).await;
    let profile = sousou_bot::profile::load(&st.engine, &brand).await;
    let resolved = profile.resolved(&brand);
    let mut synced = 0usize;
    let mut errors = Vec::new();
    for ep in &st.config.bot_endpoints {
        if ep.token.trim().is_empty() {
            continue;
        }
        match sousou_bot::profile::push_to_token(&ep.token, &resolved).await {
            Ok(()) => synced += 1,
            Err(e) => errors.push(format!("@{}: {}", ep.username, e)),
        }
    }
    // 子 Bot：名称保留各自自定义名，简介/描述强制跟随平台模板。
    if let Ok(instances) = st.engine.storage.list_bot_instances().await {
        for inst in instances.into_iter().filter(|i| i.is_active) {
            let Ok(token) = sousou_bot::token_crypto::decrypt_token(&inst.token_cipher) else {
                tracing::warn!(
                    "skip profile sync for sub-bot @{}: token decrypt failed",
                    inst.bot_username
                );
                continue;
            };
            let name = match sousou_bot::profile::validate_sub_bot_name(&inst.bot_name, &brand) {
                Ok(name) => name,
                Err(e) => {
                    errors.push(format!("@{}: {e}", inst.bot_username));
                    let _ = st
                        .engine
                        .storage
                        .set_bot_instance_profile_state(
                            &inst.bot_username,
                            false,
                            &["name".to_string()],
                            false,
                        )
                        .await;
                    continue;
                }
            };
            let expected = sousou_bot::profile::named_profile(&profile, &brand, &name);
            match sousou_bot::profile::push_to_token(&token, &expected).await {
                Ok(()) => {
                    synced += 1;
                    let _ = st
                        .engine
                        .storage
                        .set_bot_instance_profile_state(&inst.bot_username, true, &[], true)
                        .await;
                }
                Err(e) => {
                    errors.push(format!("@{}: {}", inst.bot_username, e));
                    let _ = st
                        .engine
                        .storage
                        .set_bot_instance_profile_state(&inst.bot_username, false, &[], false)
                        .await;
                }
            }
        }
    }
    Ok(Json(json!({
        "ok": true,
        "profile": profile,
        "resolved": resolved,
        "synced": synced,
        "errors": errors,
    })))
}
pub async fn admin_list_hot_categories(State(st): State<AdminState>) -> ApiResult {
    let categories = st.engine.storage.list_hot_categories().await?;
    Ok(Json(json!({ "categories": categories })))
}

pub async fn admin_upsert_hot_category(
    State(st): State<AdminState>,
    Json(body): Json<HotCategoryReq>,
) -> ApiResult {
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("name is required"));
    }
    let existing = st.engine.storage.list_hot_categories().await.unwrap_or_default();
    let slug = body
        .slug
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            existing
                .iter()
                .find(|c| c.name == name)
                .map(|c| c.slug.clone())
                .unwrap_or_else(|| format!("hot-{}", Utc::now().timestamp_millis()))
        });
    let sort = body.sort.unwrap_or_else(|| {
        existing
            .iter()
            .find(|c| c.slug == slug)
            .map(|c| c.sort)
            .unwrap_or_else(|| existing.iter().map(|c| c.sort).max().unwrap_or(0) + 10)
    });
    let enabled = body.enabled.unwrap_or_else(|| {
        existing.iter().find(|c| c.slug == slug).map(|c| c.enabled).unwrap_or(true)
    });
    // 后台新建/编辑只维护名称与图标；关键词种子是内部匹配数据，编辑时不得被清空。
    let keywords = body.keywords.unwrap_or_else(|| {
        existing
            .iter()
            .find(|c| c.slug == slug)
            .map(|c| c.keywords.clone())
            .unwrap_or_default()
    });
    let cat = st
        .engine
        .storage
        .upsert_hot_category(&sousou_core::HotCategory {
            id: 0,
            slug: slug.clone(),
            emoji: body.emoji.unwrap_or_default(),
            name: name.to_string(),
            keywords,
            sort,
            enabled,
        })
        .await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_category.upsert", &slug, &json!({ "name": cat.name }))
        .await;
    Ok(Json(json!({ "ok": true, "category": cat })))
}

#[derive(Deserialize)]
pub struct ReorderHotCategoriesReq {
    pub slugs: Vec<String>,
}

pub async fn admin_reorder_hot_categories(
    State(st): State<AdminState>,
    Json(body): Json<ReorderHotCategoriesReq>,
) -> ApiResult {
    let updated = st.engine.storage.reorder_hot_categories(&body.slugs).await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_category.reorder", "hot_categories", &json!({ "count": updated }))
        .await;
    Ok(Json(json!({ "ok": true, "updated": updated })))
}

pub async fn admin_delete_hot_category(
    State(st): State<AdminState>,
    axum::extract::Path(slug): axum::extract::Path<String>,
) -> ApiResult {
    let slug = slug.trim();
    if slug.is_empty() {
        return Err(ApiError::bad_request("slug is required"));
    }
    let deleted = st.engine.storage.delete_hot_category(slug).await?;
    if !deleted {
        return Err(ApiError::not_found(format!("hot category {slug}")));
    }
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_category.delete", slug, &json!({}))
        .await;
    Ok(Json(json!({ "ok": true, "slug": slug })))
}

#[derive(Deserialize)]
pub struct HotKeywordsAdminQuery {
    pub window: Option<String>,
    pub limit: Option<usize>,
    pub q: Option<String>,
}

pub async fn admin_list_hot_keywords(
    State(st): State<AdminState>,
    Query(q): Query<HotKeywordsAdminQuery>,
) -> ApiResult {
    let window = q
        .window
        .as_deref()
        .and_then(HotWindow::from_code)
        .unwrap_or(HotWindow::DEFAULT);
    let limit = q.limit.unwrap_or(200).clamp(1, 1000);
    let now = Utc::now();
    let (from, to) = window.range(now);
    let rows = st.engine.storage.hot_keywords(from, to, limit.max(300)).await?;
    let categories = st.engine.storage.list_hot_categories().await.unwrap_or_default();
    let meta = st.engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let meta_map: std::collections::HashMap<String, &sousou_core::HotKeywordMeta> =
        meta.iter().map(|m| (m.keyword.to_lowercase(), m)).collect();
    let cat_names: std::collections::HashMap<i64, String> =
        categories.iter().map(|c| (c.id, c.name.clone())).collect();

    let needle = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_lowercase());
    let merged = sousou_core::hot::merge_hot_keywords(rows, &meta, true);
    let items: Vec<serde_json::Value> = merged
        .into_iter()
        .filter(|(kw, _)| needle.as_ref().map(|n| kw.to_lowercase().contains(n)).unwrap_or(true))
        .take(limit)
        .map(|(kw, count)| {
            let m = meta_map.get(&kw.to_lowercase());
            json!({
                "keyword": kw,
                "count": count,
                "category_id": m.and_then(|x| x.category_id),
                "category_name": m.and_then(|x| x.category_id).and_then(|id| cat_names.get(&id).cloned()),
                "enabled": m.map(|x| x.enabled).unwrap_or(true),
                "sort": m.map(|x| x.sort).unwrap_or(0),
                "managed": m.map(|x| x.sort > 0 || !x.enabled).unwrap_or(false),
            })
        })
        .collect();
    let cats: Vec<serde_json::Value> = categories
        .iter()
        .map(|c| json!({ "id": c.id, "slug": c.slug, "emoji": c.emoji, "name": c.name, "sort": c.sort, "enabled": c.enabled, "keywords": c.keywords }))
        .collect();
    Ok(Json(json!({
        "window": window.code(),
        "label": window.label(),
        "items": items,
        "categories": cats,
    })))
}

#[derive(Deserialize)]
pub struct HotKeywordUpsertReq {
    pub keyword: String,
    pub category_id: Option<i64>,
    pub enabled: Option<bool>,
    pub sort: Option<i32>,
}

pub async fn admin_upsert_hot_keyword(
    State(st): State<AdminState>,
    Json(body): Json<HotKeywordUpsertReq>,
) -> ApiResult {
    let keyword = body.keyword.trim();
    if keyword.is_empty() {
        return Err(ApiError::bad_request("keyword is required"));
    }
    let existing = st.engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let key = keyword.to_lowercase();
    let current = existing.iter().find(|m| m.keyword == key);
    let sort = body.sort.unwrap_or_else(|| {
        current
            .map(|m| m.sort)
            .filter(|s| *s > 0)
            .unwrap_or_else(|| existing.iter().map(|m| m.sort).max().unwrap_or(0) + 10)
    });
    let saved = st
        .engine
        .storage
        .upsert_hot_keyword_meta(&sousou_core::HotKeywordMeta {
            keyword: keyword.to_string(),
            category_id: body.category_id.or_else(|| current.and_then(|m| m.category_id)),
            enabled: body.enabled.unwrap_or_else(|| current.map(|m| m.enabled).unwrap_or(true)),
            sort,
        })
        .await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_keyword.upsert", &saved.keyword, &json!({ "category_id": saved.category_id }))
        .await;
    Ok(Json(json!({ "ok": true, "meta": saved })))
}

#[derive(Deserialize)]
pub struct ReorderHotKeywordsReq {
    pub keywords: Vec<String>,
}

pub async fn admin_reorder_hot_keywords(
    State(st): State<AdminState>,
    Json(body): Json<ReorderHotKeywordsReq>,
) -> ApiResult {
    // 热搜页里的自然热搜词可能还没有运营覆盖行；排序前先补一行默认 meta。
    let existing = st.engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let known: std::collections::HashSet<String> =
        existing.iter().map(|m| m.keyword.to_lowercase()).collect();
    for kw in &body.keywords {
        let key = kw.to_lowercase();
        if !known.contains(&key) {
            let _ = st
                .engine
                .storage
                .upsert_hot_keyword_meta(&sousou_core::HotKeywordMeta {
                    keyword: kw.clone(),
                    category_id: None,
                    enabled: true,
                    sort: 0,
                })
                .await;
        }
    }
    let updated = st.engine.storage.reorder_hot_keywords(&body.keywords).await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_keyword.reorder", "hot_keywords", &json!({ "count": updated }))
        .await;
    Ok(Json(json!({ "ok": true, "updated": updated })))
}

// ---------------------------------------------------------------------------
// 我的群频道（Mini App 群管页）：只返回签名 initData 对应用户绑定的群组/频道
// ---------------------------------------------------------------------------

pub async fn webapp_growth(
    headers: HeaderMap,
    State(st): State<AdminState>,
) -> ApiResult {
    let session = crate::webapp_session(&headers, &st).await;
    let bot_username = session
        .as_ref()
        .and_then(|s| s.bot_username.clone())
        .or_else(|| crate::default_bot_username(&st.config));
    let Some(uid) = session.map(|s| s.uid) else {
        return Ok(Json(json!({
            "authenticated": false,
            "bot_username": bot_username,
            "groups": [],
            "summary": null,
        })));
    };
    let data = sousou_bot::queries::owner_growth(&st.engine, uid).await;
    Ok(Json(json!({
        "authenticated": true,
        "bot_username": bot_username,
        "groups": data.chats,
        "summary": data.summary,
    })))
}

/// MiniApp「我的」页：账户总资产 + 订单 + 增长概要，一次返回。
pub async fn webapp_me(
    headers: HeaderMap,
    State(st): State<AdminState>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let uid = session.uid;
    let wallet = st.engine.storage.get_wallet(uid).await?;
    let orders: Vec<serde_json::Value> = st
        .engine
        .storage
        .list_payment_orders_for_user(uid, 10)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|o| {
            json!({
                "order_id": o.order_id,
                "amount_cents": o.amount_cents,
                "paid_cents": o.paid_cents,
                "status": o.status,
                "created_at": o.created_at,
                "paid_at": o.paid_at,
                "payment_url": if o.status == "pending" || o.status == "created" { o.payment_url } else { None },
            })
        })
        .collect();
    let provider = st.payment.as_ref().map(|payment| {
        json!({
            "provider": payment.provider().id(),
            "name": payment.provider().display_name(),
            "currency": payment.provider().currency(),
            "token": payment.provider().token(),
            "network": payment.provider().network(),
            "min_cents": payment.settings().min_cents,
            "max_cents": payment.settings().max_cents,
        })
    });
    let growth = sousou_bot::queries::owner_growth(&st.engine, uid).await;
    let bot_username = session
        .bot_username
        .clone()
        .or_else(|| crate::default_bot_username(&st.config));
    Ok(Json(json!({
        "authenticated": true,
        "bot_username": bot_username,
        "wallet": wallet,
        "orders": orders,
        "provider": provider,
        "summary": growth.summary,
    })))
}
#[derive(Deserialize)]
pub struct GroupSecurityPolicyReq {
    pub chat_id: i64,
    pub strategy: String,
}

/// 通过 Miniapp 为群组应用一键安全/增长策略（仅群主本人可操作）。
pub async fn set_group_security_policy(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<GroupSecurityPolicyReq>,
) -> ApiResult {
    let Some(uid) = crate::webapp_session(&headers, &st).await.map(|s| s.uid) else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let Some(mut gs) = st.engine.storage.get_group_settings(req.chat_id).await? else {
        return Err(ApiError::not_found(format!("chat {}", req.chat_id)));
    };
    if gs.owner_tg_uid != uid {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "not the owner of this chat"));
    }
    if gs.chat_type.eq_ignore_ascii_case("channel") {
        return Err(ApiError::bad_request("security policies are only for groups"));
    }
    let strategy = req.strategy.trim().to_ascii_lowercase();
    let default_words: Vec<String> = vec![
        "加微信".into(),
        "加QQ".into(),
        "刷单".into(),
        "兼职".into(),
        "博彩".into(),
        "色情".into(),
        "代开发票".into(),
        "贷款".into(),
        "返利".into(),
        "USDT".into(),
        "空投".into(),
        "免费领取".into(),
    ];
    let modules = match strategy.as_str() {
        "robust" => {
            gs.safe_mode = true;
            gs.captcha_enabled = true;
            if gs.shield_words.len() < 12 {
                gs.shield_words = default_words.clone();
            }
            json!({
                "safe_governance": true,
                "join_management": true,
                "welcome": false,
                "quick_menu": false,
                "keyword_reply": false,
                "timed_message": false,
                "points_checkin": false,
                "lottery": false,
                "search_earnings": false,
                "index_promotion": false,
                "stats": false,
                "permissions": false,
                "profile": false,
                "basic_anti_spam": true,
                "channel_alias_cleanup": true,
                "join_verification": true,
                "new_member_restriction": true,
                "shield_words": 12,
                "link_cleanup": false,
                "forward_cleanup": false,
                "anti_flood": false,
            })
        }
        "strict" => {
            gs.safe_mode = true;
            gs.captcha_enabled = true;
            if gs.shield_words.len() < 12 {
                gs.shield_words = default_words.clone();
            }
            json!({
                "safe_governance": true,
                "join_management": true,
                "welcome": false,
                "quick_menu": false,
                "keyword_reply": false,
                "timed_message": false,
                "points_checkin": false,
                "lottery": false,
                "search_earnings": false,
                "index_promotion": false,
                "stats": false,
                "permissions": false,
                "profile": false,
                "basic_anti_spam": true,
                "channel_alias_cleanup": true,
                "join_verification": true,
                "new_member_restriction": true,
                "shield_words": 12,
                "link_cleanup": true,
                "forward_cleanup": true,
                "anti_flood": true,
            })
        }
        "growth" => {
            if gs.welcome_config.is_none() {
                gs.welcome_config = Some(json!({
                    "text": "欢迎加入本群！请先阅读群规，友好交流。",
                    "delete_after_secs": 60
                }));
            }
            if gs.auto_delete_secs == 0 {
                gs.auto_delete_secs = 60;
            }
            json!({
                "safe_governance": false,
                "join_management": false,
                "welcome": true,
                "quick_menu": false,
                "keyword_reply": false,
                "timed_message": false,
                "points_checkin": true,
                "lottery": true,
                "search_earnings": false,
                "index_promotion": false,
                "stats": false,
                "permissions": false,
                "profile": false,
                "basic_anti_spam": false,
                "channel_alias_cleanup": false,
                "join_verification": false,
                "new_member_restriction": false,
                "shield_words": gs.shield_words.len(),
                "link_cleanup": false,
                "forward_cleanup": false,
                "anti_flood": false,
                "welcome_auto_delete_secs": 60,
                "checkin_points": true,
                "speak_points": true,
                "invite_points": true,
                "service_msg_cleanup": true,
                "public_index": false,
                "self_recommend": false,
                "mutual_push": false,
            })
        }
        other => return Err(ApiError::bad_request(format!("unknown strategy: {other}"))),
    };
    st.engine.storage.upsert_group_settings(&gs).await?;
    let key = format!("group_security:{}", gs.chat_id);
    let payload = json!({ "strategy": strategy, "modules": modules });
    st.engine.storage.put_setting(&key, &payload).await?;
    Ok(Json(json!({ "ok": true, "chat_id": gs.chat_id, "strategy": strategy, "modules": modules })))
}

#[derive(Deserialize)]
pub struct GroupGrowthToggleReq {
    pub chat_id: i64,
    pub key: String,
    pub value: bool,
}

/// 切换群/频道的增长开关（自动自荐 / 互推），仅群主本人可操作。
pub async fn toggle_group_growth(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<GroupGrowthToggleReq>,
) -> ApiResult {
    let Some(uid) = crate::webapp_session(&headers, &st).await.map(|s| s.uid) else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let Some(gs) = st.engine.storage.get_group_settings(req.chat_id).await? else {
        return Err(ApiError::not_found(format!("chat {}", req.chat_id)));
    };
    if gs.owner_tg_uid != uid {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "not the owner of this chat"));
    }
    let key = req.key.trim().to_ascii_lowercase();
    if key != "self_recommend" && key != "mutual_push" {
        return Err(ApiError::bad_request(format!("unknown growth key: {key}")));
    }
    let setting_key = format!("group_growth:{}", gs.chat_id);
    let mut cur = st
        .engine
        .storage
        .get_setting(&setting_key)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    if !cur.is_object() {
        cur = json!({});
    }
    cur[key.as_str()] = json!(req.value);
    st.engine.storage.put_setting(&setting_key, &cur).await?;
    Ok(Json(json!({ "ok": true, "chat_id": gs.chat_id, "key": key, "value": req.value, "growth": cur })))
}

#[cfg(test)]
mod submission_weight_tests {
    use super::*;

    #[test]
    fn default_weights_are_valid_and_normalized() {
        let weights = default_algorithm_weights();
        validate_algorithm_weights(&weights).unwrap();
        assert!((weight(&weights["channel"], "quality", 0.0) + weight(&weights["channel"], "freshness", 0.0) - 1.0).abs() < 0.01);
    }

    #[test]
    fn submission_score_and_targets_follow_thresholds() {
        let weights = default_algorithm_weights();
        let channel = score_for_submission("channel", None, 120, &weights);
        let group = score_for_submission("group", None, 120, &weights);
        assert!((0.0..=1.0).contains(&channel));
        assert!((0.0..=1.0).contains(&group));
        let targets = ranking_targets_for("channel", 120, true, &weights);
        assert!(targets.contains(&"channel"));
        assert!(targets.contains(&"newcomer"));
        assert!(targets.contains(&"video"));
        assert!(ranking_targets_for("channel", 10, false, &weights).is_empty());
    }

    #[test]
    fn invalid_weight_sum_is_rejected() {
        let mut weights = default_algorithm_weights();
        weights["channel"]["quality"] = json!(0.9);
        assert!(validate_algorithm_weights(&weights).is_err());
    }
}

// ----------------------------------------------------------------------------
// 收录观察期：3 天窗口 → 自动收录 / 自动驳回 / 掉管理员即时驳回
// ----------------------------------------------------------------------------

const OBSERVATION_HOURS: i64 = 72;
const OBSERVATION_MIN_POSTS: i64 = 10;
const OBSERVATION_MIN_SCORE: f64 = 0.20;

fn window_score(peer: Option<&TgPeer>, stats: &PeerWindowStats) -> f64 {
    let quality = peer.map(|p| p.quality_score).unwrap_or(0.5);
    let avg_views = if stats.posts > 0 {
        stats.views as f64 / stats.posts as f64
    } else {
        0.0
    };
    let reach = (avg_views / 5000.0).clamp(0.0, 1.0);
    let engage_raw = if stats.views > 0 {
        (stats.forwards + stats.replies * 2) as f64 / stats.views as f64
    } else {
        0.0
    };
    let engage = (engage_raw * 20.0).clamp(0.0, 1.0);
    (0.6 * quality + 0.25 * reach + 0.15 * engage).clamp(0.0, 1.0)
}

async fn notify_submitter(st: &AdminState, tg_uid: i64, text: &str) {
    if tg_uid <= 0 {
        return;
    }
    let Some(endpoint) = st.config.bot_endpoints.first() else {
        return;
    };
    let base = std::env::var("TELOXIDE_API_URL")
        .unwrap_or_else(|_| "https://api.telegram.org".to_string());
    let url = format!("{}/bot{}/sendMessage", base.trim_end_matches('/'), endpoint.token);
    let body = json!({ "chat_id": tg_uid, "text": text });
    match reqwest::Client::new().post(&url).json(&body).send().await {
        Ok(resp) if resp.status().is_success() => {}
        Ok(resp) => tracing::warn!("notify submitter failed: {}", resp.status()),
        Err(e) => tracing::warn!("notify submitter error: {e}"),
    }
}

async fn capture_submission_snapshot(st: &AdminState, review: &SubmissionReview, score: f64) {
    let peer = st
        .engine
        .storage
        .get_peer(review.chat_id)
        .await
        .ok()
        .flatten();
    let hot_categories = st
        .engine
        .storage
        .list_hot_categories()
        .await
        .unwrap_or_default();
    let peer_categories = st
        .engine
        .storage
        .peer_hot_categories(&[review.chat_id])
        .await
        .unwrap_or_default();
    let mut categories: Vec<Value> = Vec::new();
    let peer_category = peer_categories.get(&review.chat_id).and_then(|v| *v);
    if let Some(p) = peer.as_ref() {
        if let Some(cat) = peer_category
            .and_then(|id| hot_categories.iter().find(|c| c.id == id))
        {
            categories.push(json!({
                "id": cat.id,
                "name": cat.name,
                "emoji": cat.emoji,
            }));
        }
        if p.is_nsfw
            && !categories
                .iter()
                .any(|c| c.get("name").and_then(Value::as_str) == Some("成人内容"))
        {
            categories.push(json!({
                "id": Value::Null,
                "name": "成人内容",
                "emoji": "🔞",
            }));
        }
    }
    let snapshot = json!({
        "channel": review.source_bot_username.clone(),
        "source": review.submitted_by,
        "kind": review.kind.clone(),
        "chat_title": review.chat_title.clone(),
        "chat_username": review.chat_username.clone(),
        "member_count": peer.as_ref().map(|p| p.member_count).unwrap_or(review.member_count),
        "tgcred_score": peer.as_ref().map(|p| p.tgcred_score).unwrap_or(0.0),
        "quality_score": peer.as_ref().map(|p| p.quality_score).unwrap_or(0.5),
        "grade": peer.as_ref().map(|p| p.tier.clone()).unwrap_or_default(),
        "score": score,
        "categories": categories,
        "is_nsfw": peer.as_ref().map(|p| p.is_nsfw).unwrap_or(false),
        "captured_at": Utc::now(),
    });
    let mut stored = review.clone();
    stored.snapshot = snapshot;
    let _ = st.engine.storage.upsert_submission_review(&stored).await;
}

async fn reject_submission(st: &AdminState, review: &SubmissionReview, note: &str, source: &str) {
    if let Ok(Some(updated)) = st
        .engine
        .storage
        .review_submission(review.id, "rejected", None, None, note, 0)
        .await
    {
        capture_submission_snapshot(
            st,
            &updated,
            updated.corrected_score.unwrap_or(updated.algorithm_score),
        )
        .await;
    }
    let _ = st
        .engine
        .storage
        .record_peer_review(&PeerReview {
            peer_id: review.chat_id,
            verdict: "reject".to_string(),
            reason_code: source.to_string(),
            source: "system".to_string(),
            note: note.to_string(),
            reviewed_at: Utc::now(),
        })
        .await;
    audit(
        st,
        "submission.reject",
        &format!("submission:{}", review.id),
        json!({ "source": source, "note": note }),
    )
    .await;
    notify_submitter(st, review.submitted_by, note).await;
}

async fn approve_submission(
    st: &AdminState,
    review: &SubmissionReview,
    score: f64,
    source: &str,
) -> Result<Vec<String>> {
    let updated = st
        .engine
        .storage
        .review_submission(review.id, "approved", None, Some(score), "", 0)
        .await?
        .ok_or_else(|| SousouError::NotFound(format!("submission {}", review.id)))?;
    let _ = st
        .engine
        .storage
        .record_peer_review(&PeerReview {
            peer_id: review.chat_id,
            verdict: "accept".to_string(),
            reason_code: source.to_string(),
            source: "system".to_string(),
            note: String::new(),
            reviewed_at: Utc::now(),
        })
        .await;
    let weights = load_algorithm_weights(st).await;
    let targets = apply_submission_to_rankings(st, &updated, &weights).await?;
    capture_submission_snapshot(st, &updated, score).await;
    audit(
        st,
        "submission.approve",
        &format!("submission:{}", review.id),
        json!({ "source": source, "score": score, "ranking_targets": targets }),
    )
    .await;
    notify_submitter(
        st,
        review.submitted_by,
        &format!(
            "✅ 你的收录申请已通过（综合分 {:.2}），已进入 E 级收录并开启 30 天新秀榜扶持。",
            score
        ),
    )
    .await;
    Ok(targets)
}

pub async fn evaluate_observations(st: &AdminState) {
    let observations = match st.engine.storage.list_open_submission_observations().await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("load observations failed: {e}");
            return;
        }
    };
    for mut observation in observations {
        let Some(review) = st
            .engine
            .storage
            .get_submission_review(observation.submission_id)
            .await
            .ok()
            .flatten()
        else {
            continue;
        };
        if review.status != "observing" {
            observation.decided_at = Some(Utc::now());
            observation.decision_source = "stale".to_string();
            let _ = st
                .engine
                .storage
                .upsert_submission_observation(&observation)
                .await;
            continue;
        }
        let settings = st
            .engine
            .storage
            .get_group_settings(review.chat_id)
            .await
            .ok()
            .flatten();
        let is_admin = settings
            .as_ref()
            .map(|g| g.bot_is_admin)
            .unwrap_or(review.bot_admin);
        if !is_admin {
            let note = format!(
                "检测到「{}」被解除了管理员权限，本次收录申请失败，请在目标频道/群组将机器人设为管理员后重新提交收录申请。",
                if review.chat_title.trim().is_empty() {
                    review.chat_id.to_string()
                } else {
                    review.chat_title.clone()
                }
            );
            reject_submission(st, &review, &note, "admin_lost").await;
            observation.last_checked_at = Some(Utc::now());
            observation.decided_at = Some(Utc::now());
            observation.decision_source = "admin_lost".to_string();
            let _ = st
                .engine
                .storage
                .upsert_submission_observation(&observation)
                .await;
            continue;
        }
        if Utc::now() - observation.started_at < chrono::Duration::hours(OBSERVATION_HOURS) {
            continue;
        }
        let stats = st
            .engine
            .storage
            .peer_window_stats(&[review.chat_id], 3)
            .await
            .unwrap_or_default()
            .get(&review.chat_id)
            .cloned()
            .unwrap_or_default();
        let peer = st.engine.storage.get_peer(review.chat_id).await.ok().flatten();
        let score = window_score(peer.as_ref(), &stats);
        observation.last_checked_at = Some(Utc::now());
        observation.sample_posts = stats.posts as i32;
        observation.metric_score = score;
        if stats.posts < OBSERVATION_MIN_POSTS || score < OBSERVATION_MIN_SCORE {
            let note = format!(
                "3 天观察期结束：综合分 {:.2}，样本 {} 条，未达到收录门槛（≥{:.2} 且样本 ≥{} 条），本次申请自动驳回。",
                score,
                stats.posts,
                OBSERVATION_MIN_SCORE,
                OBSERVATION_MIN_POSTS
            );
            reject_submission(st, &review, &note, "auto_reject").await;
            observation.decided_at = Some(Utc::now());
            observation.decision_source = "auto_reject".to_string();
        } else {
            let _ = approve_submission(st, &review, score, "auto_approve").await;
            observation.decided_at = Some(Utc::now());
            observation.decision_source = "auto_approve".to_string();
        }
        let _ = st
            .engine
            .storage
            .upsert_submission_observation(&observation)
            .await;
    }
}

// ----------------------------------------------------------------------------
// 采集管理：渠道配置 + 统一采集任务队列 + 采集列表
// ----------------------------------------------------------------------------

pub async fn admin_list_collection_sources(State(st): State<AdminState>) -> ApiResult {
    let rows = st.engine.storage.list_collection_sources().await?;
    Ok(Json(json!({ "sources": rows })))
}

#[derive(Deserialize)]
pub struct CollectionSourceReq {
    #[serde(default)]
    pub id: i64,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub mode: Option<String>,
    pub target: Option<String>,
    pub enabled: Option<bool>,
    pub priority: Option<i32>,
    pub rate_limit_per_min: Option<i32>,
    pub max_pages: Option<i32>,
    pub reply_timeout_secs: Option<i32>,
    pub parser_version: Option<String>,
    pub bound_account: Option<String>,
    pub note: Option<String>,
}

fn valid_source_mode(kind: &str, mode: &str) -> bool {
    match kind {
        "search_group" => matches!(mode, "listen" | "active" | "listen_active"),
        "third_party_bot" => matches!(mode, "active" | "fallback"),
        _ => false,
    }
}

pub async fn admin_upsert_collection_source(
    State(st): State<AdminState>,
    Json(body): Json<CollectionSourceReq>,
) -> ApiResult {
    let existing = if body.id > 0 {
        let rows = st.engine.storage.list_collection_sources().await?;
        let found = rows.into_iter().find(|s| s.id == body.id);
        if found.is_none() {
            return Err(ApiError::not_found(format!("collection source #{}", body.id)));
        }
        found
    } else {
        None
    };

    let kind = body
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|s| s.kind.clone()))
        .unwrap_or_default();
    if !matches!(kind.as_str(), "search_group" | "third_party_bot") {
        return Err(ApiError::bad_request(
            "kind must be search_group or third_party_bot",
        ));
    }
    let default_mode = if kind == "search_group" { "listen" } else { "fallback" };
    let mode = body
        .mode
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|s| s.mode.clone()))
        .unwrap_or_else(|| default_mode.to_string());
    if !valid_source_mode(&kind, &mode) {
        return Err(ApiError::bad_request(format!(
            "invalid mode {mode} for {kind}"
        )));
    }
    let target = body
        .target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|s| s.target.clone()))
        .unwrap_or_default();
    if target.is_empty() {
        return Err(ApiError::bad_request("target is required"));
    }
    let name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|s| s.name.clone()))
        .unwrap_or_else(|| target.clone());

    let source = CollectionSource {
        id: body.id,
        name,
        kind,
        mode,
        target,
        enabled: body.enabled.or_else(|| existing.as_ref().map(|s| s.enabled)).unwrap_or(true),
        priority: body.priority.or_else(|| existing.as_ref().map(|s| s.priority)).unwrap_or(10),
        rate_limit_per_min: body
            .rate_limit_per_min
            .or_else(|| existing.as_ref().map(|s| s.rate_limit_per_min))
            .unwrap_or(6)
            .clamp(1, 600),
        max_pages: body
            .max_pages
            .or_else(|| existing.as_ref().map(|s| s.max_pages))
            .unwrap_or(20)
            .clamp(1, 200),
        reply_timeout_secs: body
            .reply_timeout_secs
            .or_else(|| existing.as_ref().map(|s| s.reply_timeout_secs))
            .unwrap_or(15)
            .clamp(1, 300),
        parser_version: body
            .parser_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| existing.as_ref().map(|s| s.parser_version.clone()))
            .unwrap_or_else(|| "v1".to_string()),
        bound_account: match body.bound_account.as_deref() {
            Some(v) => {
                let t = v.trim();
                if t.is_empty() { None } else { Some(t.to_string()) }
            }
            None => existing.as_ref().and_then(|s| s.bound_account.clone()),
        },
        note: body
            .note
            .or_else(|| existing.as_ref().map(|s| s.note.clone()))
            .unwrap_or_default(),
        last_cursor: existing.as_ref().and_then(|s| s.last_cursor.clone()),
        last_activity_at: existing.as_ref().and_then(|s| s.last_activity_at),
        last_error: existing.as_ref().map(|s| s.last_error.clone()).unwrap_or_default(),
        created_at: existing.as_ref().and_then(|s| s.created_at),
        updated_at: existing.as_ref().and_then(|s| s.updated_at),
    };
    let saved = st.engine.storage.upsert_collection_source(&source).await?;
    audit(
        &st,
        "collection_source.upsert",
        &saved.id.to_string(),
        json!({ "kind": saved.kind, "mode": saved.mode, "enabled": saved.enabled }),
    )
    .await;
    Ok(Json(json!({ "source": saved })))
}

pub async fn admin_delete_collection_source(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let deleted = st.engine.storage.delete_collection_source(id).await?;
    if !deleted {
        return Err(ApiError::not_found(format!("collection source #{id}")));
    }
    audit(&st, "collection_source.delete", &id.to_string(), json!({})).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct CollectionTasksQuery {
    state: Option<String>,
    kind: Option<String>,
    source_id: Option<i64>,
    limit: Option<usize>,
}

pub async fn admin_list_collection_tasks(
    State(st): State<AdminState>,
    Query(q): Query<CollectionTasksQuery>,
) -> ApiResult {
    let state = q
        .state
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let kind = q
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let limit = clamp_limit(q.limit, 200, 1000);
    let tasks = st
        .engine
        .storage
        .list_collection_tasks(state, kind, q.source_id, limit)
        .await?;
    Ok(Json(json!({ "tasks": tasks })))
}

#[derive(Deserialize)]
pub struct CreateCollectionTaskReq {
    pub kind: String,
    pub target: String,
    pub source_id: Option<i64>,
    pub trigger: Option<String>,
    pub priority: Option<i32>,
    pub immediate: Option<bool>,
    pub payload: Option<Value>,
}

pub async fn admin_create_collection_task(
    State(st): State<AdminState>,
    Json(body): Json<CreateCollectionTaskReq>,
) -> ApiResult {
    let kind = body.kind.trim().to_ascii_lowercase();
    if !matches!(
        kind.as_str(),
        "keyword_collect" | "link_collect" | "submission_collect"
    ) {
        return Err(ApiError::bad_request(
            "kind must be keyword_collect, link_collect or submission_collect",
        ));
    }
    let target = body.target.trim();
    if target.is_empty() {
        return Err(ApiError::bad_request("target is required"));
    }
    let trigger = body
        .trigger
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("manual")
        .to_string();
    if !matches!(
        trigger.as_str(),
        "own_search" | "group_listen" | "group_active" | "bot_fallback" | "harvest" | "submission" | "manual"
    ) {
        return Err(ApiError::bad_request(format!("unknown trigger: {trigger}")));
    }
    let immediate = body.immediate.unwrap_or(false);
    let priority = if immediate { 100 } else { body.priority.unwrap_or(10) };
    if let Some(source_id) = body.source_id {
        let sources = st.engine.storage.list_collection_sources().await?;
        match sources.into_iter().find(|s| s.id == source_id) {
            Some(s) if s.enabled => {}
            Some(_) => return Err(ApiError::bad_request("source is disabled")),
            None => return Err(ApiError::bad_request(format!("unknown source #{source_id}"))),
        }
    }
    let payload = body.payload.unwrap_or_else(|| json!({}));
    let task = if kind == "keyword_collect" && payload.as_object().map(|o| o.is_empty()).unwrap_or(true) {
        st.crawler
            .enqueue_keyword_task(target, body.source_id, &trigger, priority)
            .await?
    } else {
        st.engine
            .storage
            .create_collection_task(&CollectionTask {
                kind,
                source_id: body.source_id,
                target: target.to_string(),
                trigger,
                priority,
                state: "queued".to_string(),
                payload,
                ..Default::default()
            })
            .await?
    };
    audit(
        &st,
        "collection_task.create",
        &task.id.to_string(),
        json!({ "kind": task.kind, "target": task.target, "priority": task.priority, "immediate": immediate }),
    )
    .await;
    Ok(Json(json!({ "task": task, "immediate": immediate })))
}

pub async fn admin_retry_collection_task(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let tasks = st.engine.storage.list_collection_tasks(None, None, None, 1000).await?;
    let Some(task) = tasks.into_iter().find(|t| t.id == id) else {
        return Err(ApiError::not_found(format!("collection task #{id}")));
    };
    if task.state == "processing" {
        return Err(ApiError::bad_request("task is currently processing; retry after lease expiry"));
    }
    let Some(requeued) = st.engine.storage.retry_collection_task(id).await? else {
        return Err(ApiError::not_found(format!("collection task #{id}")));
    };
    audit(&st, "collection_task.retry", &id.to_string(), json!({})).await;
    Ok(Json(json!({ "task": requeued })))
}

#[derive(Deserialize)]
pub struct CollectionListQuery {
    kind: Option<String>,
    category: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

pub async fn admin_collection_list(
    State(st): State<AdminState>,
    Query(q): Query<CollectionListQuery>,
) -> ApiResult {
    let kind = q.kind.as_deref().unwrap_or("all").trim().to_ascii_lowercase();
    let category = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all")
        .map(str::to_string);
    let needle = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let limit = clamp_limit(q.limit, 200, 500);

    let peers = st
        .engine
        .storage
        .search_peers_admin(needle, None, 1000, 0)
        .await?;
    let categories = st.engine.storage.list_hot_categories().await.unwrap_or_default();
    let tasks = st
        .engine
        .storage
        .list_collection_tasks(None, None, None, 1000)
        .await
        .unwrap_or_default();

    // 来源归因：任务 payload.result_peer_ids 反查关键词与来源渠道（不建第二张结果表）。
    let mut origin_by_peer: HashMap<i64, (Option<i64>, String, String)> = HashMap::new();
    for t in &tasks {
        let keyword = t
            .payload
            .get("keyword")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| if t.kind == "keyword_collect" { t.target.clone() } else { String::new() });
        let source_name = t
            .payload
            .get("source_name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| t.trigger.clone());
        let ids = t
            .payload
            .get("result_peer_ids")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for v in ids {
            if let Some(pid) = v.as_i64() {
                origin_by_peer.entry(pid).or_insert((Some(t.id), source_name.clone(), keyword.clone()));
            }
        }
    }

    let mut rows: Vec<Value> = Vec::new();
    for view in peers {
        let p = view.peer;
        if kind != "all" && p.peer_type != kind {
            continue;
        }
        if let Some(cat) = category.as_deref() {
            let ok = if cat == "none" {
                view.hot_category_id.is_none()
            } else {
                view.hot_category_id.map(|id| id.to_string() == cat).unwrap_or(false)
            };
            if !ok {
                continue;
            }
        }
        let origin = origin_by_peer.get(&p.id);
        rows.push(json!({
            "id": p.id,
            "title": p.title,
            "username": p.username,
            "kind": p.peer_type,
            "tier": p.tier,
            "status": p.status,
            "hot_category_id": view.hot_category_id,
            "member_count": p.member_count,
            "doc_count": view.doc_count,
            "is_nsfw": p.is_nsfw,
            "source": origin.map(|o| o.1.clone()).unwrap_or_default(),
            "keyword": origin.map(|o| o.2.clone()).unwrap_or_default(),
            "task_id": origin.and_then(|o| o.0),
            "updated_at": p.updated_at,
        }));
    }
    rows.sort_by(|a, b| {
        let ta = a.get("tier").and_then(|v| v.as_str()).unwrap_or("D");
        let tb = b.get("tier").and_then(|v| v.as_str()).unwrap_or("D");
        tier_sort_key(ta)
            .cmp(&tier_sort_key(tb))
            .then_with(|| a.get("updated_at").and_then(|v| v.as_str()).cmp(&b.get("updated_at").and_then(|v| v.as_str())))
    });
    rows.truncate(limit);
    Ok(Json(json!({
        "rows": rows,
        "categories": categories.iter().map(|c| json!({
            "id": c.id, "slug": c.slug, "name": c.name, "emoji": c.emoji,
        })).collect::<Vec<_>>(),
    })))
}

fn tier_sort_key(tier: &str) -> u8 {
    match tier.trim().to_ascii_uppercase().as_str() {
        "G" => 0,
        "F" => 1,
        "E" => 2,
        "D" => 3,
        _ => 4,
    }
}

pub async fn admin_get_collection_switches(State(st): State<AdminState>) -> ApiResult {
    let switches =
        sousou_crawler::collection::load_collection_switches(st.engine.storage.as_ref()).await;
    Ok(Json(json!(switches)))
}

#[derive(Deserialize)]
pub struct CollectionSwitchesReq {
    pub federation_search_enabled: Option<bool>,
    pub harvest_enabled: Option<bool>,
}

pub async fn admin_set_collection_switches(
    State(st): State<AdminState>,
    Json(body): Json<CollectionSwitchesReq>,
) -> ApiResult {
    let mut switches =
        sousou_crawler::collection::load_collection_switches(st.engine.storage.as_ref()).await;
    if let Some(v) = body.federation_search_enabled {
        switches.federation_search_enabled = v;
    }
    if let Some(v) = body.harvest_enabled {
        switches.harvest_enabled = v;
    }
    let saved =
        sousou_crawler::collection::save_collection_switches(st.engine.storage.as_ref(), &switches)
            .await?;
    audit(&st, "collection_switches.update", "collection", json!(saved)).await;
    Ok(Json(json!(saved)))
}

#[derive(Deserialize)]
pub struct SearchTasksQuery {
    pub status: Option<String>,
    pub source: Option<String>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

pub async fn admin_list_search_tasks(
    State(st): State<AdminState>,
    Query(q): Query<SearchTasksQuery>,
) -> ApiResult {
    let status = q
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let source = q
        .source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let needle = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let limit = clamp_limit(q.limit, 200, 1000);
    let tasks = st
        .engine
        .storage
        .list_search_tasks(status, source, needle, limit)
        .await?;
    Ok(Json(json!({ "tasks": tasks })))
}

pub async fn admin_search_task_events(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let Some(task) = st.engine.storage.get_search_task(id).await? else {
        return Err(ApiError::not_found(format!("search task #{id}")));
    };
    let events = st.engine.storage.list_search_task_events(id, 500).await?;
    Ok(Json(json!({ "task": task, "events": events })))
}




