//! 管理后台 HTTP 接入层（门面）：`AdminState`、`build_admin_router` 装配与启动。
//!
//! 非 console 路由在 `routes/`（payments / dashboard / index / webapp / traffic /
//! observability / crawler）；后台用例在 `console/`。本文件只做装配，不放业务 handler。

use axum::{
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use sousou_core::*;
use sousou_crawler::ThreeChannelCrawler;
use sousou_index::SearchEngine;
use sousou_payments::PaymentService;
use std::sync::Arc;
use tower_http::cors::CorsLayer;
use tracing::info;

pub mod console;
pub mod indexer;
pub mod leaf;
mod rate_limit;
pub mod webapp_auth;

pub mod routes;

use crate::routes::*;

/// Signed Mini App data older than this is rejected.
///
/// X-13：Telegram 只在打开小程序那一刻签一次 initData，Mini App 每次冷启动都会拿到新的
/// initData，所以这个窗口不需要「覆盖一整天」。原先 24 小时意味着被截获的 initData 可以在
/// 一天内无限次重放（配合 `webapp_create_order` 这类写接口尤其危险）。收到 1 小时。
const WEBAPP_INIT_MAX_AGE_SECS: i64 = 3600;

#[derive(Clone)]
pub struct AdminState {
    pub config: AppConfig,
    pub engine: Arc<SearchEngine>,
    pub crawler: Arc<ThreeChannelCrawler>,
    pub payment: Option<Arc<PaymentService>>,
}

pub fn build_admin_router(state: AdminState) -> Router {
    Router::new()
        .route("/", get(serve_dashboard))
        .route("/admin/admin.css", get(serve_dashboard_css))
        .route("/admin/admin.js", get(serve_dashboard_js))
        .route("/admin/js/{*path}", get(serve_dashboard_module))
        .route("/feed", get(serve_feed_app))
        .route("/feed.js", get(serve_feed_js))
        .route("/api/health", get(health_check))
        .route("/api/metrics", get(get_metrics))
        .route("/r/{token}", get(traffic_redirect))
        .route("/api/weights", get(get_weights).put(update_weights))
        .route("/api/search/explain", post(explain_search))
        .merge(internal_index_routes())
        .route("/api/traffic/open", post(open_traffic_token_webapp))
        .route("/api/webapp/invite-link", get(webapp_invite_link))
        .route("/api/search/like", post(webapp_like_result))
        .route("/api/search/result-open", post(webapp_result_open))
        .route("/api/dimensions", get(console::public_dimensions))
        .route("/api/menu", get(console::public_menu))
        .route("/api/brand", get(console::public_brand))
        .route("/api/rankings", get(console::public_rankings))
        .route("/api/hot-keywords", get(console::public_hot_keywords))
        .route("/api/discover/categories", get(console::public_discover_categories))
        .route("/api/webapp/growth", get(console::webapp_growth))
        .route("/api/webapp/me", get(console::webapp_me))
        .route(
            "/api/webapp/preferences",
            get(console::webapp_get_preferences).put(console::webapp_put_preferences),
        )
        .route("/api/webapp/behavior", get(console::webapp_behavior))
        .route("/api/webapp/discovery/feedback", post(webapp_discovery_feedback))
        .route("/api/webapp/discovery/events", post(webapp_discovery_event))
        .route("/api/webapp/tasks", get(console::webapp_tasks))
        .route("/api/webapp/bots", get(console::webapp_list_bots))
        .route("/api/webapp/bots/{username}/name", post(console::webapp_rename_bot))
        .route("/api/webapp/bots/{username}/active", post(console::webapp_set_bot_active))
        .route("/api/webapp/bots/{username}", axum::routing::delete(console::webapp_delete_bot))
        .route("/api/webapp/growth/policy", post(console::set_group_security_policy))
        .route("/api/webapp/growth/toggle", post(console::toggle_group_growth))
        .route("/api/webapp/growth/index", post(console::apply_group_indexing))
        // X-8: agent 端点要求 admin token（x-admin-token）。此前三个 handler 只信自报
        // node_id，任何人都能注册节点、领任务、把别人的租约回写成完成。
        .route("/api/agent/heartbeat", post(console::agent_heartbeat))
        .route("/api/agent/tasks/claim", post(console::agent_claim_task))
        .route("/api/agent/tasks/{id}/complete", post(console::agent_complete_task))
        .route("/api/tgcred/recompute", post(trigger_tgcred))
        .route("/api/crawler/accounts", get(list_accounts))
        .route("/api/crawler/accounts/{id}/roles", axum::routing::post(set_crawler_account_roles))
        .route("/api/crawler/queue", get(list_queue))
        .route("/api/crawler/submit", post(submit_crawl))
        .route("/api/blacklist", get(list_blacklist).post(add_blacklist))
        .route("/api/payments/usdt-webhook", post(usdt_deposit_webhook))
        .route("/api/payments/epusdt/notify", post(epusdt_notify))
        .route("/api/webapp/wallet/order", post(webapp_create_order))
        .merge(payment_admin_routes(state.clone()))
        .merge(console::console_routes(state.clone()))
        // X-4: 进程内写接口限流（只作用于白名单写路径，超限 429）。挂在 CORS 内层，
        // 这样被 429 的响应也带 CORS 头，MiniApp 能读到错误而不是网络错误。
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            rate_limit::rate_limit_writes,
        ))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

pub async fn run_admin_server(state: AdminState) -> Result<()> {
    let bind_addr = state.config.admin_bind_addr.clone();
    let app = build_admin_router(state);
    let listener = tokio::net::TcpListener::bind(&bind_addr)
        .await
        .map_err(|e| SousouError::Internal(format!("bind admin {bind_addr} failed: {e}")))?;
    info!("Web Admin & White-box Explain Console listening at http://{bind_addr}");
    axum::serve(listener, app)
        .await
        .map_err(|e| SousouError::Internal(format!("admin server error: {e}")))?;
    Ok(())
}

fn check_admin_token(headers: &HeaderMap, expected: &str) -> std::result::Result<(), (StatusCode, Json<serde_json::Value>)> {
    let provided = headers
        .get("x-admin-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if token_matches(provided, expected) {
        Ok(())
    } else {
        Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid or missing x-admin-token" })),
        ))
    }
}

/// B06/B09：允许由内部分面接口聚合的 fast field 白名单。
pub(crate) const INDEX_FACET_FIELDS: &[&str] = &[
    "doc_kind",
    "media_kind",
    "category",
    "tier",
    "language",
    "risk_tags",
    "has_media",
];

/// B08/B09：内部节点接口（leaf / indexer）共用的 token 校验。
pub(crate) fn leaf_token_ok(headers: &HeaderMap, expected: &str) -> bool {
    let provided = headers
        .get("x-leaf-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    token_matches(provided, expected)
}
/// Constant-time secret comparison. An empty `expected` means "no secret configured",
/// which fails closed: nothing can match, so every token-gated endpoint answers 401
/// (X-1: previously an empty expected disabled the check and opened the whole surface).
pub(crate) fn token_matches(provided: &str, expected: &str) -> bool {
    if expected.is_empty() {
        // Warn (not error) because this runs on every gated request and the guard is
        // already hardened — the operator just needs to know the surface is locked out.
        tracing::warn!(
            "api token is empty (ADMIN_API_TOKEN / SOUSOU_LEAF_TOKEN unset): \
             token-gated endpoints are fail-closed and will answer 401 until a token is configured"
        );
        return false;
    }
    let (a, b) = (provided.as_bytes(), expected.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Mini App 会话：签名验证通过后的用户与“当前打开它的 Bot”（可能是主 Bot，也可能是子 Bot）。
#[derive(Debug, Clone)]
pub(crate) struct WebAppSession {
    pub uid: i64,
    pub bot_username: Option<String>,
}

/// The Telegram user behind a Mini App request, only if its signed `initData` verifies
/// against one of our platform-owned bot tokens (env main bots). Never trust an id the page
/// sends by itself, and never trust user-owned sub-bot tokens for platform identity.
pub(crate) async fn webapp_session(headers: &HeaderMap, st: &AdminState) -> Option<WebAppSession> {
    let init_data = headers.get("x-telegram-init-data")?.to_str().ok()?;
    let mut tokens: Vec<String> = Vec::new();
    let mut usernames: Vec<Option<String>> = Vec::new();
    for b in &st.config.bot_endpoints {
        if !b.token.trim().is_empty() {
            tokens.push(b.token.clone());
            usernames.push(Some(b.username.clone()));
        }
    }
    // 安全边界：只信任平台自营 Bot 的 Token。用户自建子 Bot 的 Token 由用户本人掌握，
    // 若用它验证 initData，绑定人就能伪造任意用户身份访问钱包/订单，因此绝不加入验签集合。
    let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    let verified = webapp_auth::verify_init_data(init_data, &refs, now, WEBAPP_INIT_MAX_AGE_SECS)?;
    // 顺手刷新用户展示资料（昵称 / @username）；身份仍只认 verified.id。
    let _ = st
        .engine
        .storage
        .upsert_user_profile(&sousou_core::TgUserProfile {
            tg_user_id: verified.id,
            username: verified.username.clone(),
            nickname: verified.nickname.clone(),
        })
        .await;
    Some(WebAppSession {
        uid: verified.id,
        bot_username: usernames.get(verified.bot_index).cloned().flatten(),
    })
}

/// Bot username to show when a MiniApp response needs a fallback link.
pub(crate) fn default_bot_username(config: &AppConfig) -> Option<String> {
    config.bot_endpoints.first().map(|b| b.username.clone())
}
