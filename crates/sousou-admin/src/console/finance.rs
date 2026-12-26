//! 钱包与提现后台模块：余额、流水、人工调账与提现审核。
//! 从 console.rs 按金融用例纵切，路由继续由 console::console_routes 挂载。
//!
//! X-7：高危资金写操作（标记提现已打款）走**两阶段确认**。先 `POST
//! /api/admin/withdrawals/{id}/confirm-token` 领取一次性确认令牌（5 分钟有效，绑定
//! `(kind, id)`），再把它随正式请求体提交；令牌校验通过即消费（`remove`），所以
//! 前端双击 / 手工重放同一条请求都拿不到第二次成功。存储是进程内的
//! `OnceLock<Mutex<HashMap<..>>>`（与 `rate_limit.rs` 同一风格），不新增表。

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
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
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
// X-7: one-shot confirmation tokens for high-risk money writes
// ----------------------------------------------------------------------------

/// 确认令牌有效期：5 分钟。
const CONFIRM_TTL_MS: i64 = 5 * 60 * 1000;

/// `(kind, id)` 绑定的确认令牌条目。`expires_at_ms` 是 unix 毫秒。
struct ConfirmEntry {
    kind: &'static str,
    id: i64,
    expires_at_ms: i64,
}

/// 进程内令牌表：token -> (kind, id, 过期时刻)。
/// 与 `rate_limit.rs` 同风格（`OnceLock<Mutex<HashMap<..>>>`），`AdminState` 不加字段。
fn confirm_tokens() -> &'static Mutex<HashMap<String, ConfirmEntry>> {
    static TOKENS: OnceLock<Mutex<HashMap<String, ConfirmEntry>>> = OnceLock::new();
    TOKENS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 校验并**消费**一个确认令牌：命中、未过期且 `(kind, id)` 匹配才放行。
///
/// 校验通过即 `remove`（一次性），因此前端双击或手工重放同一条请求只会成功一次。
/// 返回的字符串是给调用方直接塞进 [`ApiError`] 的错误文案。
fn consume_confirm_token(kind: &str, id: i64, token: &str) -> std::result::Result<(), (&'static str, String)> {
    let hint = format!("POST /api/admin/withdrawals/{id}/confirm-token");
    let token = token.trim();
    if token.is_empty() {
        return Err((
            "missing",
            format!("missing confirm_token: call {hint} first"),
        ));
    }
    let mut tokens = match confirm_tokens().lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let now = now_unix_ms();
    // 顺手清掉过期条目，长跑进程不会无限攒 token。
    tokens.retain(|_, e| e.expires_at_ms > now);
    let Some(entry) = tokens.get(token) else {
        return Err((
            "invalid",
            format!("confirm_token is invalid, expired or already used: request a new one from {hint}"),
        ));
    };
    if entry.kind != kind || entry.id != id {
        return Err((
            "mismatch",
            "confirm_token does not match this target (kind/id): request a new one".to_string(),
        ));
    }
    tokens.remove(token);
    Ok(())
}

/// 校验失败 → HTTP 400（缺失 / 过期 / 已用 / 不匹配，前端可读 error 文案）。
fn confirm_token_error(err: (&'static str, String)) -> ApiError {
    ApiError::bad_request(err.1)
}

/// `POST /api/admin/withdrawals/{id}/confirm-token`
///
/// 领取一次性确认令牌（5 分钟有效），供 `POST /api/admin/withdrawals/{id}/paid` 使用。
/// 需要管理员鉴权（整台 console router 的 `require_admin` 中间件已覆盖）。
pub(super) async fn issue_withdrawal_confirm_token(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let token = uuid::Uuid::new_v4().simple().to_string();
    let expires_at_ms = now_unix_ms() + CONFIRM_TTL_MS;
    {
        let mut tokens = match confirm_tokens().lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let now = now_unix_ms();
        tokens.retain(|_, e| e.expires_at_ms > now);
        tokens.insert(
            token.clone(),
            ConfirmEntry {
                kind: "withdrawal",
                id,
                expires_at_ms,
            },
        );
    }
    audit(
        &st,
        "withdrawal_confirm_token_issued",
        &format!("withdrawal:{id}"),
        json!({ "expires_at_ms": expires_at_ms }),
    )
    .await;
    Ok(Json(json!({ "confirm_token": token, "expires_at": expires_at_ms })))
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
    /// X-7：一次性确认令牌（`POST .../confirm-token` 领取）。缺失/过期/重放都会被拒。
    /// 用 `Option<String>` + 手工判空：缺字段也走统一 400 文案（否则 axum 的
    /// `Json` 提取器会在反序列化阶段直接 422，前端看不到可读的 error）。
    #[serde(default)]
    confirm_token: Option<String>,
}

pub(super) async fn mark_withdrawal_paid(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<PaidReq>,
) -> ApiResult {
    // X-7：先消费一次性确认令牌，再碰资金。令牌无效直接 400，不会走到 storage。
    let token = body.confirm_token.as_deref().unwrap_or("");
    consume_confirm_token("withdrawal", id, token).map_err(confirm_token_error)?;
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
