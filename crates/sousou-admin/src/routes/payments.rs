//! 支付相关路由：支付渠道 / 订单管理（后台）、USDT 入账 webhook、MiniApp 充值下单。
//!
//! 从 `lib.rs` 按路由概念拆出（§3.7 接入层：路由文件只做「解析请求 → 调下层 → 返回」）。

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use axum::extract::Query as UrlQuery;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::info;

use crate::console;
use crate::{token_matches, webapp_session, AdminState};

#[derive(Deserialize)]
pub(crate) struct WebappCreateOrderReq {
    amount_cents: i64,
}

pub(crate) async fn webapp_create_order(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<WebappCreateOrderReq>,
) -> impl IntoResponse {
    let Some(uid) = webapp_session(&headers, &st).await.map(|s| s.uid) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid Telegram initData" })),
        );
    };
    let Some(payment) = &st.payment else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "payments are not configured" })),
        );
    };
    match payment.create_order(uid, req.amount_cents).await {
        Ok(order) => {
            let _ = st
                .engine
                .storage
                .append_audit_log(
                    "payment.create",
                    &order.order_id,
                    &json!({
                        "tg_user_id": uid,
                        "amount_cents": req.amount_cents,
                        "provider": payment.provider().id(),
                        "trade_id": order.trade_id,
                        "source": "mini_app",
                    }),
                )
                .await;
            (
                StatusCode::OK,
                Json(json!({
                    "order_id": order.order_id,
                    "trade_id": order.trade_id,
                    "payment_url": order.payment_url,
                    "status": order.status,
                    "amount_cents": order.amount_cents,
                    "expires_at": order.expires_at,
                })),
            )
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

pub(crate) fn payment_admin_routes(state: AdminState) -> Router<AdminState> {
    Router::new()
        .route("/api/payments/providers", get(list_payment_providers))
        .route("/api/payments/orders", get(list_payment_orders))
        .route("/api/payments/orders/{order_id}", get(get_payment_order))
        .route("/api/payments/epusdt/create", post(create_epusdt_order))
        .route_layer(axum::middleware::from_fn_with_state(
            state,
            console::require_admin,
        ))
}

pub(crate) async fn list_payment_providers(State(st): State<AdminState>) -> impl IntoResponse {
    match &st.payment {
        Some(payment) => (
            StatusCode::OK,
            Json(json!({
                "provider": payment.provider().id(),
                "name": payment.provider().display_name(),
                "currency": payment.provider().currency(),
                "token": payment.provider().token(),
                "network": payment.provider().network(),
                "min_cents": payment.settings().min_cents,
                "max_cents": payment.settings().max_cents,
            })),
        ),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "payments are not configured" })),
        ),
    }
}

#[derive(Deserialize)]
pub(crate) struct CreatePaymentOrderReq {
    tg_user_id: i64,
    amount_cents: i64,
}

pub(crate) async fn create_epusdt_order(
    State(st): State<AdminState>,
    Json(req): Json<CreatePaymentOrderReq>,
) -> impl IntoResponse {
    let Some(payment) = &st.payment else {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "payments are not configured" })));
    };
    if payment.provider().id() != "epusdt" {
        return (StatusCode::CONFLICT, Json(json!({ "error": "active provider is not epusdt" })));
    }
    match payment.create_order(req.tg_user_id, req.amount_cents).await {
        Ok(order) => {
            let _ = st
                .engine
                .storage
                .append_audit_log(
                    "payment.create",
                    &order.order_id,
                    &json!({
                        "tg_user_id": req.tg_user_id,
                        "amount_cents": req.amount_cents,
                        "provider": payment.provider().id(),
                        "trade_id": order.trade_id,
                    }),
                )
                .await;
            (
            StatusCode::OK,
            Json(json!({
                "order_id": order.order_id,
                "trade_id": order.trade_id,
                "payment_url": order.payment_url,
                "status": order.status,
                "amount_cents": order.amount_cents,
                "fiat_currency": order.fiat_currency,
                "fiat_amount": order.fiat_amount,
                "expires_at": order.expires_at,
            })),
            )
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

pub(crate) async fn list_payment_orders(
    State(st): State<AdminState>,
    UrlQuery(params): UrlQuery<LimitQuery>,
) -> impl IntoResponse {
    let limit = params.limit.unwrap_or(50).clamp(1, 500);
    match st.engine.storage.list_payment_orders(limit).await {
        Ok(orders) => {
            // 汇总走全量聚合（不受 limit 截断）；订单数少的场景下与前端自算一致，
            // 超过 limit 时不再少算 —— 「订单数/待支付/已支付/累计入账」4 个 tile 都读它。
            let summary = st
                .engine
                .storage
                .payment_orders_summary()
                .await
                .unwrap_or_default();
            (
                StatusCode::OK,
                Json(json!({ "orders": orders, "summary": summary })),
            )
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct LimitQuery {
    limit: Option<usize>,
}

pub(crate) async fn get_payment_order(
    State(st): State<AdminState>,
    axum::extract::Path(order_id): axum::extract::Path<String>,
) -> impl IntoResponse {
    match st.engine.storage.get_payment_order_by_order_id(&order_id).await {
        Ok(Some(order)) => (StatusCode::OK, Json(json!({ "order": order }))),
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({ "error": "order not found" }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

pub(crate) async fn epusdt_notify(State(st): State<AdminState>, body: axum::body::Bytes) -> impl IntoResponse {
    let Some(payment) = &st.payment else {
        return (StatusCode::SERVICE_UNAVAILABLE, "fail");
    };
    match payment.handle_notification("epusdt", &body).await {
        Ok(order) => {
            info!(
                order_id = order.order_id,
                paid_cents = order.paid_cents,
                "EPUSDT payment settled"
            );
            (StatusCode::OK, "ok")
        }
        Err(e) => {
            tracing::warn!("EPUSDT callback rejected: {e}");
            (StatusCode::BAD_REQUEST, "fail")
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct UsdtWebhookPayload {
    pub secret: String,
    pub tx_hash: String,
    pub tg_user_id: i64,
    pub amount_usdt_cents: i64,
    pub chain: String, // "TRC20" | "TON"
}

/// X-6：legacy USDT webhook 单笔入账上限（`amount_usdt_cents` 是 cent 单位）。
/// 1000 USDT = 100_000 cents；超过即拒绝，避免一条伪造/回放请求把广告钱包打满。
pub(crate) const LEGACY_WEBHOOK_MAX_AMOUNT_CENTS: i64 = 100_000;
/// X-6：`tx_hash` 长度上限（真实 TRC20/TON 哈希远短于此，超长即视为垃圾输入）。
pub(crate) const LEGACY_WEBHOOK_MAX_TX_HASH_CHARS: usize = 128;

pub(crate) async fn usdt_deposit_webhook(
    State(st): State<AdminState>,
    Json(payload): Json<UsdtWebhookPayload>,
) -> impl IntoResponse {
    if !st.config.payment_legacy_webhook_enabled {
        return (
            StatusCode::GONE,
            Json(json!({ "error": "legacy payment webhook is disabled; use /api/payments/epusdt/notify" })),
        );
    }
    // X-6: constant-time secret compare (and fail-closed: an empty configured
    // secret matches nothing, so the endpoint answers 401 instead of opening up).
    if !token_matches(&payload.secret, &st.config.payment_webhook_secret) {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid webhook secret" })));
    }
    if payload.amount_usdt_cents <= 0
        || payload.amount_usdt_cents > LEGACY_WEBHOOK_MAX_AMOUNT_CENTS
        || payload.tx_hash.trim().is_empty()
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "amount_usdt_cents must be in 1..=100000 cents and tx_hash non-empty" })),
        );
    }
    // X-6: tx_hash length cap + chain whitelist (only the two chains the product supports).
    if payload.tx_hash.trim().chars().count() > LEGACY_WEBHOOK_MAX_TX_HASH_CHARS {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "tx_hash is too long" })),
        );
    }
    if !matches!(payload.chain.as_str(), "TRC20" | "TON") {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "chain must be TRC20 or TON" })),
        );
    }
    match st
        .engine
        .storage
        .credit_ad_wallet(
            payload.tg_user_id,
            payload.amount_usdt_cents,
            &payload.tx_hash,
            &format!("{} recharge", payload.chain),
        )
        .await
    {
        Ok(wallet) => (StatusCode::OK, Json(json!({ "credited": true, "wallet": wallet }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}
