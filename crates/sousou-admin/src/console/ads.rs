//! 广告与支付渠道后台模块：广告位目录、广告订单状态机与支付渠道配置。
//! 从 console.rs 按广告/支付用例纵切，路由继续由 console::console_routes 挂载。

use super::{audit, clamp_limit, ApiError, ApiResult};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sousou_core::*;
use crate::AdminState;

// ----------------------------------------------------------------------------
// Ads
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct ListParams {
    pub(super) status: Option<String>,
    pub(super) limit: Option<usize>,
}

// ----------------------------------------------------------------------------
// 统一广告系统：广告位目录（ad_slots）+ 广告订单状态机（ad_orders）
// ----------------------------------------------------------------------------

pub(super) async fn admin_ad_options() -> ApiResult {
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

pub(super) async fn admin_list_ad_slots(State(st): State<AdminState>) -> ApiResult {
    let slots = st.engine.storage.list_ad_slots(true).await?;
    Ok(Json(json!({ "slots": slots })))
}

pub(super) async fn admin_upsert_ad_slot(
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

pub(super) async fn admin_delete_ad_slot(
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
pub(super) struct AdOrdersQuery {
    status: Option<String>,
    kind: Option<String>,
    owner: Option<i64>,
    q: Option<String>,
    limit: Option<usize>,
}

pub(super) async fn admin_list_ad_orders(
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
pub(super) struct AdReviewReq {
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

pub(super) async fn admin_review_ad_order(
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
pub(super) struct AdDeliverReq {
    #[serde(default)]
    message_id: Option<i64>,
}

pub(super) async fn admin_deliver_ad_order(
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
pub(super) struct AdIssueReq {
    error: String,
}

pub(super) async fn admin_ad_order_issue(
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
pub(super) struct AdRefundReq {
    #[serde(default)]
    note: String,
}

pub(super) async fn admin_refund_ad_order(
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

pub(super) async fn admin_get_payment_channels(State(st): State<AdminState>) -> ApiResult {
    Ok(Json(json!({ "channel": payment_channel_view(&st).await })))
}

#[derive(Deserialize)]
pub(super) struct PaymentChannelsReq {
    pub enabled: Option<bool>,
    pub min_cents: Option<i64>,
    pub max_cents: Option<i64>,
    pub credit_mode: Option<String>,
}

pub(super) async fn admin_set_payment_channels(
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
