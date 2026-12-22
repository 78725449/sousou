//! 钱包与提现后台模块：余额、流水、人工调账与提现审核。
//! 从 console.rs 按金融用例纵切，路由继续由 console::console_routes 挂载。

use super::{
    audit, clamp_limit, enqueue_notify, status_filter, ApiError, ApiResult, ListParams,
    MAX_ADJUST_CENTS,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sousou_core::*;
use crate::AdminState;

pub(super) async fn list_wallets(State(st): State<AdminState>, Query(p): Query<ListParams>) -> ApiResult {
    let wallets = st.engine.storage.list_wallets(clamp_limit(p.limit, 100, 500)).await?;
    Ok(Json(json!(wallets)))
}

pub(super) async fn wallet_detail(State(st): State<AdminState>, Path(uid): Path<i64>) -> ApiResult {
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
pub(super) struct AdjustReq {
    balance: BalanceKind,
    /// Signed: positive credits (manual top-up), negative debits.
    amount_cents: i64,
    memo: String,
    /// Client-chosen idempotency key so a double-submitted form applies once.
    request_id: Option<String>,
}

pub(super) async fn adjust_wallet(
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
pub(super) struct TxParams {
    uid: Option<i64>,
    limit: Option<usize>,
}

pub(super) async fn list_transactions(State(st): State<AdminState>, Query(p): Query<TxParams>) -> ApiResult {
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

pub(super) async fn list_withdrawals(State(st): State<AdminState>, Query(p): Query<ListParams>) -> ApiResult {
    let list = st
        .engine
        .storage
        .list_withdrawals(status_filter(&p.status), None, clamp_limit(p.limit, 100, 500))
        .await?;
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
pub(super) struct PaidReq {
    payout_tx_hash: String,
}

pub(super) async fn mark_withdrawal_paid(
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
pub(super) struct RejectReq {
    reason: String,
}

pub(super) async fn reject_withdrawal(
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
