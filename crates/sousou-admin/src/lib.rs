use axum::{
    extract::{Path, Query as UrlQuery, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sousou_core::*;
use sousou_crawler::{SnowballTarget, ThreeChannelCrawler};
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

const DASHBOARD_HTML: &str = include_str!("admin/index.html");
const DASHBOARD_CSS: &str = include_str!("admin/admin.css");
const DASHBOARD_JS: &str = include_str!("admin/admin.js");

/// The console renders crawled, attacker-controlled text, so the page runs under a
/// strict CSP: scripts only from our own origin and Trusted Types enforced, which turns
/// any accidental string-to-innerHTML into a hard error instead of an XSS.
const DASHBOARD_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
    img-src 'self' data:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; \
    require-trusted-types-for 'script'; trusted-types 'none'";
const FEED_HTML: &str = include_str!("feed.html");
const FEED_JS: &str = include_str!("feed.js");

/// The feed runs inside Telegram (and is framed by Telegram Web), loads Telegram's SDK and
/// renders crawled text: own scripts plus telegram.org only, no inline script.
const FEED_CSP: &str = "default-src 'none'; script-src 'self' https://telegram.org; style-src 'self' 'unsafe-inline'; \
    connect-src 'self'; img-src 'self' data: https:; base-uri 'none'; form-action 'none'";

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

#[derive(Deserialize)]
struct WebappCreateOrderReq {
    amount_cents: i64,
}

async fn webapp_create_order(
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

fn payment_admin_routes(state: AdminState) -> Router<AdminState> {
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

async fn list_payment_providers(State(st): State<AdminState>) -> impl IntoResponse {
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
struct CreatePaymentOrderReq {
    tg_user_id: i64,
    amount_cents: i64,
}

async fn create_epusdt_order(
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

async fn list_payment_orders(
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
struct LimitQuery {
    limit: Option<usize>,
}

async fn get_payment_order(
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

async fn epusdt_notify(State(st): State<AdminState>, body: axum::body::Bytes) -> impl IntoResponse {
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

fn internal_index_routes() -> Router<AdminState> {
    Router::new()
        .route("/api/index/leaf/retrieve", post(leaf::leaf_retrieve))
        .route("/api/index/lexical/upsert", post(indexer::lexical_upsert))
        .route("/api/index/lexical/remove", post(indexer::lexical_remove))
        .route("/api/index/lexical/catalog", get(indexer::lexical_catalog))
        .route("/api/index/lexical/facets", get(indexer::lexical_facets))
        .route("/api/index/lexical/stats", get(indexer::lexical_stats))
        .route("/api/index/lexical/janitor", post(indexer::lexical_janitor))
        .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024))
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

/// Rejects weights that would break ranking (NaN, negative, absurd magnitudes).
fn validate_weights(w: &RankingWeights) -> std::result::Result<(), String> {
    let floats = [
        ("bm25_weight", w.bm25_weight),
        ("vector_weight", w.vector_weight),
        ("tgcred_weight", w.tgcred_weight),
        ("video_quality_weight", w.video_quality_weight),
        ("engagement_weight", w.engagement_weight),
        ("quality_weight", w.quality_weight),
        ("adult_interest_weight", w.adult_interest_weight),
        ("freshness_weight", w.freshness_weight),
        ("bayesian_ctr_weight", w.bayesian_ctr_weight),
        ("user_affinity_weight", w.user_affinity_weight),
        ("media_code_exact_boost", w.media_code_exact_boost),
        ("bait_clip_penalty", w.bait_clip_penalty),
        ("impersonation_scam_penalty", w.impersonation_scam_penalty),
    ];
    for (name, v) in floats {
        if !v.is_finite() || !(0.0..=5.0).contains(&v) {
            return Err(format!("{name} must be within 0..=5"));
        }
    }
    if !(0.0..=1.0).contains(&w.min_relative_bm25) || !(0.0..=1.0).contains(&w.min_vector_similarity) {
        return Err("relevance thresholds must be within 0..=1".into());
    }
    if w.simhash_hamming_threshold > 64 {
        return Err("simhash_hamming_threshold must be <= 64".into());
    }
    if !(1..=20).contains(&w.max_per_peer_per_page) {
        return Err("max_per_peer_per_page must be within 1..=20".into());
    }
    if !w.freshness_half_life_hours.is_finite() || w.freshness_half_life_hours <= 0.0 {
        return Err("freshness_half_life_hours must be positive".into());
    }
    Ok(())
}

async fn serve_dashboard() -> impl IntoResponse {
    (
        [
            (header::CONTENT_SECURITY_POLICY, DASHBOARD_CSP),
            (header::X_FRAME_OPTIONS, "DENY"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Html(DASHBOARD_HTML),
    )
}

async fn serve_dashboard_css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        DASHBOARD_CSS,
    )
}

async fn serve_dashboard_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        DASHBOARD_JS,
    )
}

/// ????????? ES Module?????????????????????????
fn dashboard_module(path: &str) -> Option<&'static str> {
    Some(match path {
        "core.js" => include_str!("admin/js/core.js"),
        "navigation.js" => include_str!("admin/js/navigation.js"),
        "shell.js" => include_str!("admin/js/shell.js"),
        "views/dashboard.js" => include_str!("admin/js/views/dashboard.js"),
        "views/ads.js" => include_str!("admin/js/views/ads.js"),
        "views/finance.js" => include_str!("admin/js/views/finance.js"),
        "views/users.js" => include_str!("admin/js/views/users.js"),
        "views/collection.js" => include_str!("admin/js/views/collection.js"),
        "views/rules.js" => include_str!("admin/js/views/rules.js"),
        "views/ranking.js" => include_str!("admin/js/views/ranking.js"),
        "views/system.js" => include_str!("admin/js/views/system.js"),
        "views/bot_menu.js" => include_str!("admin/js/views/bot_menu.js"),
        "views/menu_editor/state.js" => include_str!("admin/js/views/menu_editor/state.js"),
        "views/menu_editor/phone.js" => include_str!("admin/js/views/menu_editor/phone.js"),
        "views/menu_editor/context.js" => include_str!("admin/js/views/menu_editor/context.js"),
        "views/menu_editor/inspector.js" => include_str!("admin/js/views/menu_editor/inspector.js"),
        "views/menu_editor/token_editor.js" => include_str!("admin/js/views/menu_editor/token_editor.js"),
        "views/menu_editor/drag.js" => include_str!("admin/js/views/menu_editor/drag.js"),
        "views/bots.js" => include_str!("admin/js/views/bots.js"),
        _ => return None,
    })
}

async fn serve_dashboard_module(Path(path): Path<String>) -> Response {
    let Some(source) = dashboard_module(&path) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        source,
    )
        .into_response()
}

async fn serve_feed_app() -> impl IntoResponse {
    (
        [
            (header::CONTENT_SECURITY_POLICY, FEED_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Html(FEED_HTML),
    )
}

async fn serve_feed_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        FEED_JS,
    )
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

#[derive(Deserialize)]
struct WebappLikeReq {
    doc_id: String,
    doc_kind: String,
    #[serde(default)]
    traffic_token: Option<String>,
    #[serde(default)]
    task_id: Option<i64>,
}

fn webapp_actor(
    session: Option<&WebAppSession>,
    st: &AdminState,
    entry_kind: EntryKind,
) -> ActorContext {
    let uid = session.map(|s| s.uid);
    let bot = session
        .and_then(|s| s.bot_username.clone())
        .or_else(|| default_bot_username(&st.config))
        .unwrap_or_default();
    ActorContext::new(
        uid,
        if uid.is_some() {
            IdentitySource::TelegramInitData
        } else {
            IdentitySource::Unknown
        },
        0,
        bot,
        None,
        ChatKind::Private,
        entry_kind,
        String::new(),
    )
}

/// MiniApp 邀请中心：服务端签发 referral token 深链（不在前端拼 inviter uid）。
async fn webapp_invite_link(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid Telegram initData" })),
        );
    };
    let bot = session
        .bot_username
        .clone()
        .or_else(|| default_bot_username(&st.config))
        .unwrap_or_default();
    let builder = TrafficLinkBuilder::live(
        st.engine.storage.as_ref(),
        0,
        bot,
        st.config.public_base_url.as_deref(),
    );
    match builder
        .referral_deep_link(session.uid, EntryKind::DeepLink)
        .await
    {
        Ok(Some(link)) => (StatusCode::OK, Json(json!({ "link": link }))),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "invite link unavailable" })),
        ),
    }
}

/// MiniApp 搜索结果点赞：写入 `miniapp_like` 语义事件 + 内部排序点击状态（`record_click`），匿名/伪造调用拒绝。
/// 内部 `doc.clicks` 同时承接 Inline 选中/点赞等学习信号，不作为干净的漏斗点击口径。
async fn webapp_like_result(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<WebappLikeReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "open inside Telegram" })));
    };
    let uid = session.uid;
    let kind = DocKind::from_str_lossy(&body.doc_kind).unwrap_or(DocKind::Video);
    let _ = st.engine.storage.record_click(&body.doc_id, Some(uid), kind).await;
    let actor = webapp_actor(Some(&session), &st, EntryKind::MiniApp);
    let mut trace = TrafficRef::default();
    if let Some(token_str) = body.traffic_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(Some(row)) = st.engine.storage.get_traffic_token(token_str).await {
            if row.is_usable(chrono::Utc::now()) {
                trace = TrafficRef::from_token(&row);
            }
        }
    }
    if !trace.has_trace() {
        if let Some(task_id) = body.task_id {
            if let Ok(Some(task)) = st.engine.storage.get_search_task(task_id).await {
                // X-12: 只认任务归属本人。匿名任务（tg_user_id=None，如匿名 MiniApp 搜索）
                // 不再能被任意用户引用去归因自己的点击。
                if task.tg_user_id == Some(uid) {
                    trace.search_task_id = Some(task.id);
                }
            }
        }
    }
    let event = TrafficEvent::new(TRAFFIC_EVENT_MINAPP_LIKE, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface("miniapp_like")
        .with_target("doc", body.doc_id.clone(), "");
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    (StatusCode::OK, Json(json!({ "liked": true })))
}

#[derive(Deserialize)]
struct WebappResultOpenReq {
    doc_id: String,
    #[serde(default)]
    task_id: Option<i64>,
}

/// MiniApp 普通结果直开前上报：只记录客户端 `miniapp_result_open` 可观测事件，不中转、不阻塞直开。
/// 身份必须来自签名 initData；任务必须属于该用户；按 用户+任务+文档 幂等。
async fn webapp_result_open(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<WebappResultOpenReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid Telegram initData" })),
        )
            .into_response();
    };
    let doc_id = body.doc_id.trim();
    if doc_id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "doc_id is required" })),
        )
            .into_response();
    }
    let Some(task_id) = body.task_id.filter(|id| *id > 0) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "task_id is required" })),
        )
            .into_response();
    };
    let task = match st.engine.storage.get_search_task(task_id).await {
        // X-12: 只认任务归属本人（匿名任务不再对任意用户开放）。
        Ok(Some(task)) if task.tg_user_id == Some(session.uid) => task,
        Ok(Some(_)) => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "search task is not owned by this user" })),
            )
                .into_response();
        }
        _ => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "search task not found" })),
            )
                .into_response();
        }
    };
    let doc = match st.engine.storage.get_document(doc_id).await {
        Ok(Some(doc)) => doc,
        _ => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "document not found" })),
            )
                .into_response();
        }
    };
    let actor = webapp_actor(Some(&session), &st, EntryKind::MiniApp);
    let trace = TrafficRef {
        search_task_id: Some(task.id),
        ..Default::default()
    };
    let mut event = TrafficEvent::new(TRAFFIC_EVENT_MINAPP_RESULT_OPEN, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface("miniapp_result")
        .with_target("doc", doc_id.to_string(), doc.url.clone())
        .with_meta(json!({ "reported_before_open": true }))
        .with_dedupe(format!(
            "miniapp_result_open:{}:{}:{}",
            session.uid, task.id, doc_id
        ));
    event.query_norm = normalize_keyword(&task.keyword);
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "doc_id": doc_id, "task_id": task.id })),
    )
        .into_response()
}

#[derive(Deserialize)]
struct WebappDiscoveryFeedbackReq {
    peer_id: i64,
    #[serde(default)]
    action: Option<String>,
}

/// 发现页「不感兴趣」反馈回写：仅验签通过的 MiniApp 用户可写；走统一事件流，不建并行反馈表。
async fn webapp_discovery_feedback(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<WebappDiscoveryFeedbackReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "missing or invalid Telegram initData" })));
    };
    let action = body.action.as_deref().unwrap_or("not_interested").trim();
    if action != "not_interested" {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "unsupported action" })));
    }
    if body.peer_id == 0 {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "peer_id is required" })));
    }
    let bot = session
        .bot_username
        .clone()
        .or_else(|| default_bot_username(&st.config))
        .unwrap_or_else(|| "unknown".to_string());
    let event = TrafficEvent {
        event_type: TRAFFIC_EVENT_NOT_INTERESTED.to_string(),
        occurred_at: Some(chrono::Utc::now()),
        received_at: Some(chrono::Utc::now()),
        tg_user_id: Some(session.uid),
        identity_source: IdentitySource::TelegramInitData.as_str().to_string(),
        entry_kind: EntryKind::MiniApp.as_str().to_string(),
        surface: "bot_discovery_feedback".to_string(),
        bot_username: bot,
        target_kind: "peer".to_string(),
        target_ref: body.peer_id.to_string(),
        attribution_level: AttributionLevel::Exact.as_str().to_string(),
        ..TrafficEvent::default()
    };
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    (StatusCode::OK, Json(json!({ "ok": true, "peer_id": body.peer_id, "action": action })))
}

#[derive(Deserialize)]
struct WebappDiscoveryEventReq {
    event: String,
    #[serde(default)]
    target_kind: Option<String>,
    target_ref: String,
    #[serde(default)]
    meta: Option<serde_json::Value>,
}

/// MiniApp 发现页曝光 / 点击回写（仅验签用户；统一并入 traffic_events，不建平行事件库）。
async fn webapp_discovery_event(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<WebappDiscoveryEventReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "missing or invalid Telegram initData" })));
    };
    let event_type = match body.event.trim() {
        "served" => TRAFFIC_EVENT_SERVED,
        "impression" => TRAFFIC_EVENT_IMPRESSION,
        "click" => TRAFFIC_EVENT_CLICK,
        _ => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "unsupported event" }))),
    };
    let target_ref = body.target_ref.trim().to_string();
    if target_ref.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "target_ref is required" })));
    }
    let bot = session
        .bot_username
        .clone()
        .or_else(|| default_bot_username(&st.config))
        .unwrap_or_else(|| "unknown".to_string());
    let mut event = TrafficEvent {
        event_type: event_type.to_string(),
        occurred_at: Some(chrono::Utc::now()),
        received_at: Some(chrono::Utc::now()),
        tg_user_id: Some(session.uid),
        identity_source: IdentitySource::TelegramInitData.as_str().to_string(),
        entry_kind: EntryKind::MiniApp.as_str().to_string(),
        surface: "miniapp_discovery".to_string(),
        bot_username: bot,
        target_kind: body.target_kind.unwrap_or_else(|| "keyword".to_string()),
        target_ref: target_ref.clone(),
        attribution_level: AttributionLevel::Exact.as_str().to_string(),
        meta: body.meta.unwrap_or_else(|| json!({})),
        ..TrafficEvent::default()
    };
    if event_type != TRAFFIC_EVENT_CLICK {
        let day = chrono::Utc::now().date_naive();
        event = event.with_dedupe(format!("miniapp:{}:{}:{}:{day}", event_type, session.uid, target_ref));
    }
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    (StatusCode::OK, Json(json!({ "ok": true, "event": event_type })))
}

/// 统一 traffic token 跳转：记录点击后 302 到签发时保存的服务端目标（不接受客户端 URL）。
/// 私聊/明确单用户令牌按 `token_bound`（无法证明实际点击者）；群聊/来源未知保持 `unknown`。
async fn traffic_redirect(
    State(st): State<AdminState>,
    Path(token): Path<String>,
) -> axum::response::Response {
    let Ok(Some(row)) = st.engine.storage.get_traffic_token(&token).await else {
        return (StatusCode::NOT_FOUND, "link not found").into_response();
    };
    if !row.is_usable(chrono::Utc::now()) {
        return (StatusCode::NOT_FOUND, "link expired").into_response();
    }
    let target = row.target_url.trim().to_string();
    if !(target.starts_with("https://") || target.starts_with("http://")) {
        return (StatusCode::NOT_FOUND, "link target invalid").into_response();
    }
    let (uid, identity, attribution) = if row.entry_kind == "bot_private" && row.creator_tg_uid > 0 {
        (
            Some(row.creator_tg_uid),
            IdentitySource::RedirectToken,
            AttributionLevel::TokenBound,
        )
    } else {
        (None, IdentitySource::Unknown, AttributionLevel::Unknown)
    };
    let actor = ActorContext::new(
        uid,
        identity,
        row.bot_id,
        row.bot_username.clone(),
        row.source_chat_id,
        ChatKind::Unknown,
        row.entry_kind_enum(),
        String::new(),
    );
    let trace = TrafficRef::from_token(&row);
    // 广告点击与菜单/普通跳转共用 token 表，但事件语义必须分开，不能都混成 click。
    let event_type = if row.purpose_enum() == Some(TrafficPurpose::AdClick) {
        TRAFFIC_EVENT_AD_CLICK
    } else {
        TRAFFIC_EVENT_CLICK
    };
    let mut event = TrafficEvent::new(event_type, &actor, &trace)
        .with_attribution(attribution)
        .with_surface("redirect")
        .with_target(&row.target_kind, row.target_ref.clone(), target.clone())
        .with_meta(json!({
            "purpose": row.purpose,
            "token_owner_uid": row.creator_tg_uid,
            "server_validated": true,
        }));
    // 广告类令牌保留签发时的关键词/名次/场景，供关键词流量快照复用。
    if let Some(placement) = row.meta.get("placement").and_then(|v| v.as_str()) {
        event.placement = placement.to_string();
    }
    if let Some(keyword_norm) = row.meta.get("keyword_norm").and_then(|v| v.as_str()) {
        event.matched_keyword_norm = keyword_norm.to_string();
    }
    if let Some(query_norm) = row.meta.get("query_norm").and_then(|v| v.as_str()) {
        event.query_norm = query_norm.to_string();
    }
    event.rank_position = row
        .meta
        .get("rank")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32);
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    if row.single_use {
        let _ = st.engine.storage.consume_traffic_token(&row.token).await;
    }
    let mut headers = HeaderMap::new();
    if let Ok(value) = axum::http::HeaderValue::from_str(&target) {
        headers.insert(header::LOCATION, value);
    }
    (StatusCode::FOUND, headers).into_response()
}

/// 真实健康检查：探一次存储可用性（`get_metrics`），存储不可用时返回 503。
///
/// 此前这里是写死的 `{"status":"ok"}`，后台「服务状态」是一条假绿灯 —— 存储/DB 挂了
/// 仍然显示正常。现在失败分支回 503 + `status: "error"`，前端 `api()` 会抛 ApiError，
/// `renderSystemSettings` 里的 `.catch(() => ({ status: 'error' }))` 兜底成 ⚠️ 异常。
/// `service` 字段名与取值保持不变（外部部署脚本/文档依赖）。
async fn health_check(State(st): State<AdminState>) -> (StatusCode, Json<serde_json::Value>) {
    match st.engine.storage.get_metrics().await {
        Ok(m) => (
            StatusCode::OK,
            Json(json!({
                "status": "ok",
                "service": "sousou-hybrid-search",
                "documents": m.total_documents,
            })),
        ),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "error",
                "service": "sousou-hybrid-search",
                "error": e.to_string(),
            })),
        ),
    }
}

/// 公开指标只暴露健康状态，不暴露原始错误、节点名或探针归属（这些只在受保护的管理端可见）。
fn redact_adapter_health_for_public(metrics: &mut serde_json::Value) {
    let Some(rows) = metrics.get_mut("adapter_health").and_then(|v| v.as_array_mut()) else {
        return;
    };
    for row in rows {
        let Some(obj) = row.as_object_mut() else { continue };
        let had_error = obj
            .get("last_error")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        obj.remove("last_error");
        obj.remove("last_node");
        obj.remove("probe_owner");
        obj.insert("last_error_present".to_string(), json!(had_error));
    }
}

async fn get_metrics(State(st): State<AdminState>) -> impl IntoResponse {
    match st.engine.storage.get_metrics().await {
        Ok(m) => {
            let mut body = serde_json::to_value(&m).unwrap_or_else(|_| json!({}));
            redact_adapter_health_for_public(&mut body);
            body["index_catalog"] = json!(st.engine.catalog_persist_stats().await);
            body["search_runtime"] = json!(st.engine.search_runtime_metrics());
            body["discovery_runtime"] = json!(sousou_core::discovery_runtime_metrics());
            (StatusCode::OK, Json(body))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}

/// X-5: reading the ranking weights is admin-only, exactly like writing them.
async fn get_weights(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let w = st.engine.weights.read().clone();
    // 错误分支是 Json<Value>（check_admin_token 的返回类型），这里统一成 Value，
    // 保证 `impl IntoResponse` 两条路径同型。
    (StatusCode::OK, Json(json!(w)))
}

async fn update_weights(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(new_weights): Json<RankingWeights>,
) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    if let Err(msg) = validate_weights(&new_weights) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": msg })));
    }
    if let Err(e) = st.engine.update_weights(new_weights.clone()).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() })));
    }
    let _ = st
        .engine
        .storage
        .append_audit_log("weights.update", "ranking_weights", &json!(new_weights))
        .await;
    info!("Hot-reloaded and persisted RankingWeights via Admin API");
    (StatusCode::OK, Json(json!({ "updated": true, "persisted": true, "weights": new_weights })))
}

#[derive(Deserialize)]
pub struct ExplainReq {
    pub query: String,
    pub category: Option<String>,
    pub video_filter: Option<String>,
    pub bot_profile: Option<String>,
    /// Generic facet map (R-11), e.g. {"video":"long"}.
    pub facets: Option<std::collections::BTreeMap<String, String>>,
    /// Result branch: all | video | group | channel | content | sticker.
    pub branch: Option<String>,
    /// 排序方式：rel（综合，默认）| new（最新）| hot（最热）。
    pub sort: Option<String>,
    /// 服务端签发的版本化翻页游标；首页不传。
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub page_size: Option<usize>,
    /// 是否过滤未成年内容（结果页开关）。
    #[serde(default)]
    pub minor_filter: bool,
    /// Miniapp 仅在新搜索的首个请求传 true；翻页/筛选/切分类不重复计入热搜。
    #[serde(default)]
    pub record_search: Option<bool>,
    /// 已有搜索任务 ID（翻页/筛选回传，用于事件归因与响应回传）。
    #[serde(default)]
    pub task_id: Option<i64>,
}

async fn explain_search(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<ExplainReq>,
) -> impl IntoResponse {
    let profile = match body.bot_profile.as_deref() {
        Some("safe_ios") => BotProfileMode::SafeIos,
        _ => BotProfileMode::FullAccess,
    };
    let session = webapp_session(&headers, &st).await;
    let uid = session.as_ref().map(|s| s.uid);
    // X-11: 匿名（无有效 Telegram initData）调用仍然降级放行，但不计入热搜/搜索日志——
    // 否则任何人都能刷热搜榜与 keywords.sea（写放大 / 榜单污染）。匿名只读不记账。
    let record_search_log = body.record_search.unwrap_or(true) && uid.is_some();
    // 封禁拦截：MiniApp 搜索入口统一闸门（与 Bot 入口共用 user_bans）。
    let banned_reason: Option<String> = match uid {
        Some(uid) => st
            .engine
            .storage
            .get_user_ban(uid)
            .await
            .ok()
            .flatten()
            .map(|b| b.reason),
        None => None,
    };
    if let Some(reason) = banned_reason {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "account banned", "reason": reason })),
        )
            .into_response();
    }
    let session_bot = session
        .as_ref()
        .and_then(|s| s.bot_username.clone())
        .or_else(|| default_bot_username(&st.config));
    let actor = webapp_actor(session.as_ref(), &st, EntryKind::MiniApp);
    let first_search = body.record_search.unwrap_or(true) && !body.query.trim().is_empty();
    let request_task_id = body.task_id;
    let filters = json!({
        "category": body.category.clone(),
        "video_filter": body.video_filter.clone(),
        "facets": body.facets.clone(),
        "branch": body.branch.clone(),
        "sort": body.sort.clone(),
        "minor_filter": body.minor_filter,
        "cursor": body.cursor,
        "page_size": body.page_size,
    });

    let task = if first_search {
        let bot_username = session_bot.clone().unwrap_or_default();
        st.engine
            .storage
            .create_search_task(&SearchTask {
                query_token: String::new(),
                entry_kind: EntryKind::MiniApp.as_str().to_string(),
                traffic_token: None,
                bot_id: 0,
                bot_username,
                chat_id: 0,
                chat_title: "MiniApp".to_string(),
                source_group_id: None,
                tg_user_id: uid,
                user_name: uid.map(|u| format!("uid:{u}")).unwrap_or_default(),
                keyword: body.query.trim().to_string(),
                filters,
                status: "running".to_string(),
                ..Default::default()
            })
            .await
            .ok()
    } else if let Some(tid) = request_task_id {
        match st.engine.storage.get_search_task(tid).await {
            // X-12: 只认任务归属本人。匿名任务（tg_user_id=None，如匿名 MiniApp 搜索）
            // 不再对任意用户开放——否则任何人都能引用别人的匿名任务归因自己的搜索。
            Ok(Some(t)) if t.tg_user_id.is_some() && t.tg_user_id == uid => Some(t),
            _ => None,
        }
    } else {
        None
    };

    // U-9：page_size（MINIAPP_PAGE_SIZE）/ explain / 入口类型 / 身份来源（匿名降级）
    // 由 for_miniapp 统一给出；MiniApp 可显式指定 page_size（clamp 1..=50）。
    let req = SearchRequest {
        category_filter: body.category.as_deref().and_then(DocKind::from_str_lossy),
        video_filter: body
            .video_filter
            .as_deref()
            .map(VideoSubFilter::from_code)
            .unwrap_or(VideoSubFilter::All),
        facets: body.facets.unwrap_or_default(),
        branch_filter: body.branch,
        minor_filter: body.minor_filter,
        sort_mode: SortMode::from_code(body.sort.as_deref().unwrap_or("rel")),
        cursor: body.cursor,
        page_size: body
            .page_size
            .unwrap_or(MINIAPP_PAGE_SIZE)
            .clamp(1, 50),
        record_search_log,
        search_task_id: task.as_ref().map(|t| t.id),
        traffic_token: task.as_ref().and_then(|t| t.traffic_token.clone()),
        ..SearchRequest::for_miniapp(
            body.query.clone(),
            uid,
            profile,
            session_bot.clone().unwrap_or_default(),
        )
    };

    // 第三方搜索只作为采集适配器，不直接进入搜索结果页（当前不做搜索时聚合）。
    let search_result = st.engine.search(req.clone()).await;

    match search_result {
        Ok(resp) => {
            if let Some(t) = &task {
                let _ = st
                    .engine
                    .storage
                    .complete_search_task(
                        t.id,
                        "done",
                        resp.hits.len() as i32,
                        resp.latency_ms as i64,
                        None,
                        "",
                    )
                    .await;
            }
            let mut value = serde_json::to_value(&resp).unwrap_or_else(|_| json!({}));
            let out_task_id = task.as_ref().map(|t| t.id).or(request_task_id);
            if let Some(obj) = value.as_object_mut() {
                if let Some(id) = out_task_id {
                    obj.insert("task_id".to_string(), json!(id));
                }
                let mut tracked_map = serde_json::Map::new();
                if uid.is_some() {
                    let trace = TrafficRef {
                        traffic_token: task.as_ref().and_then(|t| t.traffic_token.clone()),
                        search_task_id: task.as_ref().map(|t| t.id),
                        ..Default::default()
                    };
                    let builder = TrafficLinkBuilder::live(
                        st.engine.storage.as_ref(),
                        0,
                        session_bot.clone().unwrap_or_default(),
                        st.config.public_base_url.as_deref(),
                    );
                    let tracked = sousou_core::search_links::build_search_tracked_links(
                        &resp, &req, &actor, &trace, &builder,
                    )
                    .await;
                    for (order_id, tok) in tracked.ranked_ad_tokens {
                        tracked_map.insert(format!("ad_order:{order_id}"), json!(tok));
                    }
                    for (campaign_id, tok) in tracked.campaign_tokens {
                        tracked_map.insert(format!("ad_campaign:{campaign_id}"), json!(tok));
                    }
                }
                obj.insert("tracked".to_string(), json!(tracked_map));
            }
            (StatusCode::OK, Json(value)).into_response()
        }
        Err(e) => {
            if let Some(t) = &task {
                let _ = st
                    .engine
                    .storage
                    .complete_search_task(t.id, "failed", 0, 0, None, &e.to_string())
                    .await;
            }
            (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response()
        }
    }
}

#[derive(Deserialize)]
struct OpenTrafficTokenReq {
    token: String,
}

/// MiniApp 外链打开：initData 已验证用户身份；先写统一 click / ad_click 事件并返回服务端目标。
async fn open_traffic_token_webapp(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<OpenTrafficTokenReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid Telegram initData" })),
        );
    };
    let Ok(Some(row)) = st.engine.storage.get_traffic_token(&body.token).await else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "link not found" })));
    };
    if !row.is_usable(chrono::Utc::now()) {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "link expired" })));
    }
    let target = row.target_url.trim().to_string();
    let webapp_button = row.target_kind == "webapp";
    if !webapp_button && !(target.starts_with("https://") || target.starts_with("http://")) {
        return (StatusCode::CONFLICT, Json(json!({ "error": "link target invalid" })));
    }
    if row.single_use {
        let Ok(Some(_)) = st.engine.storage.consume_traffic_token(&row.token).await else {
            return (StatusCode::NOT_FOUND, Json(json!({ "error": "link already used" })));
        };
    }
    let actor = webapp_actor(Some(&session), &st, EntryKind::MiniApp);
    let trace = TrafficRef::from_token(&row);
    let surface = if webapp_button { "miniapp_webapp_button" } else { "miniapp_open" };
    let event_type = if row.purpose_enum() == Some(TrafficPurpose::AdClick) {
        TRAFFIC_EVENT_AD_CLICK
    } else {
        TRAFFIC_EVENT_CLICK
    };
    let event = TrafficEvent::new(event_type, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface(surface)
        .with_target(&row.target_kind, row.target_ref.clone(), target.clone())
        .with_meta(json!({
            "purpose": row.purpose,
            "token_owner_uid": row.creator_tg_uid,
        }));
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    if webapp_button {
        (StatusCode::OK, Json(json!({ "ok": true, "url": "" })))
    } else {
        (StatusCode::OK, Json(json!({ "url": target })))
    }
}

async fn trigger_tgcred(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    match st.engine.recompute_tgcred_graph().await {
        Ok(updated) => (StatusCode::OK, Json(json!({ "recomputed_peers": updated }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}

async fn list_accounts(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let list = st.engine.storage.list_crawler_accounts().await.unwrap_or_default();
    (StatusCode::OK, Json(json!(list)))
}

#[derive(Deserialize)]
struct CrawlerAccountRolesReq {
    roles: Vec<String>,
}

async fn set_crawler_account_roles(
    headers: HeaderMap,
    State(st): State<AdminState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<CrawlerAccountRolesReq>,
) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let mut normalized: Vec<String> = Vec::new();
    for raw in &body.roles {
        let role = raw.trim().to_ascii_lowercase();
        if role.is_empty() {
            continue;
        }
        let Some(parsed) = sousou_crawler::AccountRole::parse(&role) else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("unknown account role: {raw}") })),
            );
        };
        let s = parsed.as_str().to_string();
        if !normalized.contains(&s) {
            normalized.push(s);
        }
    }
    if normalized.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "roles cannot be empty" })),
        );
    }
    match st.crawler.mtproto_pool.set_account_roles(&id, &normalized).await {
        Some(account) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "account": account })),
        ),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("crawler account not loaded: {id}") })),
        ),
    }
}
async fn list_queue(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let list = st.engine.storage.list_submissions(50).await.unwrap_or_default();
    (StatusCode::OK, Json(json!(list)))
}

#[derive(Deserialize)]
pub struct SubmitCrawlReq {
    pub target: String,
    pub crawl_now: Option<bool>,
}

async fn submit_crawl(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<SubmitCrawlReq>,
) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    // While crawling is paused an immediate crawl is queued like any other submission.
    if req.crawl_now.unwrap_or(false) && st.config.crawler_enabled {
        match st.crawler.process_target(&req.target).await {
            Ok(indexed) => return (StatusCode::OK, Json(json!({ "mode": "immediate", "indexed": indexed }))),
            Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))),
        }
    }

    let Some(parsed) = SnowballTarget::parse_single(&req.target) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid target format" })));
    };
    let queued = st
        .engine
        .storage
        .enqueue_crawl_task(parsed.to_crawl_task("admin", 95, None))
        .await
        .unwrap_or(false);
    (StatusCode::OK, Json(json!({ "mode": "queued", "enqueued": queued })))
}

#[derive(Deserialize)]
pub struct BlacklistReq {
    pub rule_type: String,
    pub pattern: String,
    pub reason: String,
}

async fn list_blacklist(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let rules = st.engine.storage.list_blacklist_rules().await.unwrap_or_default();
    (StatusCode::OK, Json(json!(rules)))
}

async fn add_blacklist(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<BlacklistReq>,
) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    match st
        .engine
        .storage
        .add_blacklist_rule(&req.rule_type, &req.pattern, &req.reason)
        .await
    {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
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
const LEGACY_WEBHOOK_MAX_AMOUNT_CENTS: i64 = 100_000;
/// X-6：`tx_hash` 长度上限（真实 TRC20/TON 哈希远短于此，超长即视为垃圾输入）。
const LEGACY_WEBHOOK_MAX_TX_HASH_CHARS: usize = 128;

async fn usdt_deposit_webhook(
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



