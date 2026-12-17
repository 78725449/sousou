use axum::{
    extract::{Query as UrlQuery, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse},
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
const WEBAPP_INIT_MAX_AGE_SECS: i64 = 24 * 3600;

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
        .route("/feed", get(serve_feed_app))
        .route("/feed.js", get(serve_feed_js))
        .route("/api/feed", get(get_feed_timeline))
        .route("/api/feed/like", post(like_feed_item))
        .route("/api/health", get(health_check))
        .route("/api/metrics", get(get_metrics))
        .route("/api/weights", get(get_weights).put(update_weights))
        .route("/api/search/explain", post(explain_search))
        .route("/api/search/task-event", post(record_search_task_event_webapp))
        .route("/api/dimensions", get(console::public_dimensions))
        .route("/api/federation/snapshot", get(console::public_federation_snapshot))
        .route("/api/menu", get(console::public_menu))
        .route("/api/rankings", get(console::public_rankings))
        .route("/api/hot-keywords", get(console::public_hot_keywords))
        .route("/api/discover/domains", get(console::public_discover_domains))
        .route("/api/groups/mine", get(console::public_my_groups))
        .route("/api/groups/security-policy", post(console::set_group_security_policy))
        .route("/api/groups/growth-toggle", post(console::toggle_group_growth))
        .route("/api/groups/apply-indexing", post(console::apply_group_indexing))
        .route("/api/agent/heartbeat", post(console::agent_heartbeat))
        .route("/api/agent/tasks/claim", post(console::agent_claim_task))
        .route("/api/agent/tasks/{id}/complete", post(console::agent_complete_task))
        .route("/api/tgcred/recompute", post(trigger_tgcred))
        .route("/api/crawler/accounts", get(list_accounts))
        .route("/api/crawler/accounts/{id}/roles", axum::routing::post(set_crawler_account_roles))
        .route("/api/crawler/queue", get(list_queue))
        .route("/api/crawler/submit", post(submit_crawl))
        .route("/api/ads", get(list_ads).post(create_ad))
        .route("/api/blacklist", get(list_blacklist).post(add_blacklist))
        .route("/api/payments/usdt-webhook", post(usdt_deposit_webhook))
        .route("/api/payments/epusdt/notify", post(epusdt_notify))
        .route("/api/payments/webapp/wallet", get(webapp_wallet))
        .route("/api/payments/webapp/create", post(webapp_create_order))
        .merge(payment_admin_routes(state.clone()))
        .merge(console::console_routes(state.clone()))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn webapp_wallet(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    let Some(uid) = webapp_user(&headers, &st.config) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid Telegram initData" })),
        );
    };
    let wallet = match st.engine.storage.get_wallet(uid).await {
        Ok(w) => w,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": e.to_string() })),
            )
        }
    };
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
    (
        StatusCode::OK,
        Json(json!({ "wallet": wallet, "orders": orders, "provider": provider })),
    )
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
    let Some(uid) = webapp_user(&headers, &st.config) else {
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
        Ok(orders) => (StatusCode::OK, Json(json!({ "orders": orders }))),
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
    if expected.is_empty() {
        return Ok(());
    }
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

/// Constant-time secret comparison. An empty `expected` disables the check (local dev only).
pub(crate) fn token_matches(provided: &str, expected: &str) -> bool {
    if expected.is_empty() {
        return true;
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

/// The Telegram user behind a Mini App request, only if its signed `initData` verifies
/// against one of our bot tokens. Never trust an id the page sends by itself.
fn webapp_user(headers: &HeaderMap, config: &AppConfig) -> Option<i64> {
    let init_data = headers.get("x-telegram-init-data")?.to_str().ok()?;
    let tokens: Vec<&str> = config.bot_endpoints.iter().map(|b| b.token.as_str()).collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    webapp_auth::verify_init_data(init_data, &tokens, now, WEBAPP_INIT_MAX_AGE_SECS).map(|u| u.id)
}

#[derive(Deserialize)]
pub struct FeedQueryParams {
    pub tab: Option<String>,
}

async fn get_feed_timeline(
    headers: HeaderMap,
    State(st): State<AdminState>,
    UrlQuery(params): UrlQuery<FeedQueryParams>,
) -> impl IntoResponse {
    let tab = params.tab.as_deref().unwrap_or("foryou");
    let uid = webapp_user(&headers, &st.config);
    let req = match tab {
        "group" => SearchRequest {
            raw_query: "群组 交流 讨论 资源 社群".to_string(),
            branch_filter: Some("group".to_string()),
            sort_mode: SortMode::Relevance,
            page: 1,
            page_size: 20,
            tg_user_id: uid,
            bot_profile: BotProfileMode::FullAccess,
            record_search_log: false,
            ..Default::default()
        },
        "channel" => SearchRequest {
            raw_query: "频道 更新 资讯 资源 发布".to_string(),
            branch_filter: Some("channel".to_string()),
            sort_mode: SortMode::Relevance,
            page: 1,
            page_size: 20,
            tg_user_id: uid,
            bot_profile: BotProfileMode::FullAccess,
            record_search_log: false,
            ..Default::default()
        },
        "content" => SearchRequest {
            raw_query: "高清 正片 视频 内容 图文".to_string(),
            branch_filter: Some("content".to_string()),
            sort_mode: SortMode::Relevance,
            page: 1,
            page_size: 20,
            tg_user_id: uid,
            bot_profile: BotProfileMode::FullAccess,
            record_search_log: false,
            ..Default::default()
        },
        "video" => SearchRequest {
            raw_query: "高清 中字 视频 实战 正片".to_string(),
            category_filter: Some(DocKind::Video),
            video_filter: VideoSubFilter::LongForm15m,
            sort_mode: SortMode::Relevance,
            page: 1,
            page_size: 20,
            tg_user_id: uid,
            bot_profile: BotProfileMode::FullAccess,
            record_search_log: false,
            ..Default::default()
        },
        "hot" => SearchRequest {
            raw_query: "Web3 量化 高清 指南 频道".to_string(),
            sort_mode: SortMode::Popular,
            page: 1,
            page_size: 20,
            tg_user_id: uid,
            bot_profile: BotProfileMode::FullAccess,
            record_search_log: false,
            ..Default::default()
        },
        _ => {
            let mut seed_terms = String::from("高清 正片 Web3 量化 Rust 指南");
            if let Some(uid) = uid {
                if let Ok(recent) = st.engine.storage.get_user_recent_queries(uid, 4).await {
                    if !recent.is_empty() {
                        seed_terms = format!("{} {}", recent.join(" "), seed_terms);
                    }
                }
            }
            SearchRequest {
                raw_query: seed_terms,
                sort_mode: SortMode::Relevance,
                page: 1,
                page_size: 20,
                tg_user_id: uid,
                bot_profile: BotProfileMode::FullAccess,
                record_search_log: false,
            ..Default::default()
            }
        }
    };

    match st.engine.search(req).await {
        Ok(resp) => (
            StatusCode::OK,
            Json(json!({
                "tab": tab,
                "promoted": resp.top_ad,
                "items": resp.hits,
            })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        ),
    }
}

#[derive(Deserialize)]
pub struct FeedLikeReq {
    pub doc_id: String,
    pub doc_kind: String,
}

async fn like_feed_item(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<FeedLikeReq>,
) -> impl IntoResponse {
    // Likes feed the click-through signal used for ranking, so anonymous or forged
    // callers must not be able to pump them.
    let Some(uid) = webapp_user(&headers, &st.config) else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "open the feed inside Telegram" })));
    };
    let kind = DocKind::from_str_lossy(&body.doc_kind).unwrap_or(DocKind::Video);
    let _ = st.engine.storage.record_click(&body.doc_id, Some(uid), kind).await;
    (StatusCode::OK, Json(json!({ "liked": true })))
}

async fn health_check() -> impl IntoResponse {
    Json(json!({ "status": "ok", "service": "sousou-hybrid-search" }))
}

async fn get_metrics(State(st): State<AdminState>) -> impl IntoResponse {
    match st.engine.storage.get_metrics().await {
        Ok(m) => (StatusCode::OK, Json(json!(m))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}

async fn get_weights(State(st): State<AdminState>) -> impl IntoResponse {
    let w = st.engine.weights.read().clone();
    Json(w)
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
    #[serde(default)]
    pub page: Option<usize>,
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
    let uid = webapp_user(&headers, &st.config);
    let first_search = body.record_search.unwrap_or(true) && !body.query.trim().is_empty();
    let request_task_id = body.task_id;
    let filters = json!({
        "category": body.category.clone(),
        "video_filter": body.video_filter.clone(),
        "facets": body.facets.clone(),
        "branch": body.branch.clone(),
        "sort": body.sort.clone(),
        "minor_filter": body.minor_filter,
        "page": body.page,
        "page_size": body.page_size,
    });

    let task = if first_search {
        let bot_username = st
            .config
            .bot_endpoints
            .first()
            .map(|b| b.username.clone())
            .unwrap_or_default();
        st.engine
            .storage
            .create_search_task(&SearchTask {
                query_token: String::new(),
                source_kind: "miniapp".to_string(),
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
                aggregation_state: "not_needed".to_string(),
                ..Default::default()
            })
            .await
            .ok()
    } else {
        None
    };

    if first_search {
        let storage = st.engine.storage.clone();
        let query = body.query.trim().to_string();
        let task_id = task.as_ref().map(|t| t.id);
        tokio::spawn(async move {
            let switches =
                sousou_crawler::collection::load_collection_switches(storage.as_ref()).await;
            if !switches.federation_search_enabled {
                if let Some(id) = task_id {
                    let _ = storage
                        .link_search_task_collection(id, None, "disabled")
                        .await;
                }
                return;
            }
            match sousou_crawler::collection::trigger_own_search_for_task(
                storage.as_ref(),
                &query,
                task_id,
            )
            .await
            {
                Ok(Some(ct)) => {
                    if let Some(id) = task_id {
                        let _ = storage
                            .link_search_task_collection(id, Some(ct.id), "queued")
                            .await;
                    }
                }
                _ => {
                    if let Some(id) = task_id {
                        let _ = storage
                            .link_search_task_collection(id, None, "not_needed")
                            .await;
                    }
                }
            }
        });
    }

    let req = SearchRequest {
        raw_query: body.query,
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
        page: body.page.unwrap_or(1).max(1),
        page_size: body.page_size.unwrap_or(15).clamp(1, 50),
        record_search_log: body.record_search.unwrap_or(true),
        tg_user_id: uid,
        source_group_id: None,
        bot_profile: profile,
        explain: true,
    };

    match st.engine.search(req).await {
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
            if let (Some(obj), Some(id)) = (value.as_object_mut(), out_task_id) {
                obj.insert("task_id".to_string(), json!(id));
            }
            (StatusCode::OK, Json(value))
        }
        Err(e) => {
            if let Some(t) = &task {
                let _ = st
                    .engine
                    .storage
                    .complete_search_task(t.id, "failed", 0, 0, None, &e.to_string())
                    .await;
            }
            (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() })))
        }
    }
}

#[derive(Deserialize)]
struct SearchTaskEventReq {
    task_id: i64,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    doc_id: Option<String>,
    #[serde(default)]
    payload: Option<serde_json::Value>,
}

async fn record_search_task_event_webapp(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<SearchTaskEventReq>,
) -> impl IntoResponse {
    let Some(uid) = webapp_user(&headers, &st.config) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid Telegram initData" })),
        );
    };
    let Some(task) = st.engine.storage.get_search_task(body.task_id).await.ok().flatten() else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "search task not found" })),
        );
    };
    if task.tg_user_id.is_some_and(|owner| owner != uid) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "not your search task" })),
        );
    }
    let kind = body
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("open_result");
    let payload = json!({
        "target": body.target,
        "doc_id": body.doc_id,
        "extra": body.payload.unwrap_or_else(|| json!({})),
    });
    let _ = st
        .engine
        .storage
        .record_search_task_event(task.id, kind, &payload)
        .await;
    (StatusCode::OK, Json(json!({ "ok": true })))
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

async fn list_ads(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let ads = st.engine.storage.list_active_ads(true).await.unwrap_or_default();
    (StatusCode::OK, Json(json!(ads)))
}

async fn create_ad(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(ad): Json<AdCampaign>,
) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    match st.engine.storage.create_ad_campaign(ad).await {
        Ok(id) => (StatusCode::OK, Json(json!({ "campaign_id": id }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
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
    if payload.secret != st.config.payment_webhook_secret {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid webhook secret" })));
    }
    if payload.amount_usdt_cents <= 0 || payload.tx_hash.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "amount_usdt_cents must be positive and tx_hash non-empty" })),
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
