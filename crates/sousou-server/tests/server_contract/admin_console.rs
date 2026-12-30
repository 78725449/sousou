//! HTTP-level tests for the admin console API (`/api/admin/*`) and the money-moving
//! public endpoints, served by a real axum listener over the in-memory backend.

use serde_json::{json, Value};
use sousou_admin::{build_admin_router, AdminState};
use sousou_core::*;
use sousou_crawler::ThreeChannelCrawler;
use sousou_index::{seed::seed_demo_ecosystem, SearchEngine};
use sousou_storage::MemoryStorage;
use std::sync::Arc;

const TOKEN: &str = "test-admin-token";
const HOOK_SECRET: &str = "test-webhook-secret";
/// X-11：给需要 Telegram 身份（签名 initData）的测试用的自营 Bot token。
const TEST_BOT_TOKEN: &str = "123456:TEST-bot-token";

struct Harness {
    base: String,
    http: reqwest::Client,
    storage: Arc<MemoryStorage>,
    engine: Arc<SearchEngine>,

}

impl Harness {
    async fn start() -> Self {
        Self::start_with_bot_token(None).await
    }

    /// X-11: 带一个可验签的自营 Bot endpoint（签名 initData 才能通过 webapp_session）。
    async fn start_with_identity() -> Self {
        Self::start_with_bot_token(Some(TEST_BOT_TOKEN)).await
    }

    async fn start_with_bot_token(bot_token: Option<&str>) -> Self {
        // reqwest is built with rustls-no-provider: install ring once for every test client.
        let _ = sousou_bootstrap::ensure_tls_provider();
        let mut config = AppConfig::from_env();
        config.bot_endpoints.clear();
        if let Some(t) = bot_token {
            config.bot_endpoints = vec![BotEndpointConfig {
                token: t.to_string(),
                username: "sousou_test_bot".to_string(),
                profile_mode: BotProfileMode::FullAccess,
                companion_bot_username: None,
            }];
        }
        config.database_url = None;
        config.admin_api_token = TOKEN.into();
        config.payment_webhook_secret = HOOK_SECRET.into();
        // The legacy shared-secret webhook is off by default since EPUSDT went live;
        // this harness still exercises its validation/dedupe path.
        config.payment_legacy_webhook_enabled = true;

        let storage = Arc::new(MemoryStorage::new());
        let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
        seed_demo_ecosystem(&engine).await.unwrap();
        let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
        let app = build_admin_router(AdminState { config, engine: engine.clone(), crawler: crawler.clone(), payment: None });

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self {
            base: format!("http://{addr}"),
            http: reqwest::Client::new(),
            storage,
            engine,
        }
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>, token: Option<&str>) -> (u16, Value) {
        let url = format!("{}{}", self.base, path);
        let mut req = match method {
            "GET" => self.http.get(&url),
            "POST" => self.http.post(&url),
            "PUT" => self.http.put(&url),
            "PATCH" => self.http.patch(&url),
            "DELETE" => self.http.delete(&url),
            _ => unreachable!(),
        };
        if let Some(t) = token {
            req = req.header("x-admin-token", t);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn admin(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        self.call(method, path, body, Some(TOKEN)).await
    }

    /// X-11: `/api/search/explain` 带上签名 initData 身份调用（匿名不计搜索日志）。
    async fn explain(&self, init_data: &str, body: Value) -> (u16, Value) {
        let resp = self
            .http
            .post(format!("{}/api/search/explain", self.base))
            .header("x-telegram-init-data", init_data)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
}

/// X-11：给带身份调用的测试造签名 initData。
/// `Harness::start` 会 `bot_endpoints.clear()`（没有 Bot token），`webapp_session` 就
/// 验不出身份；这些测试需要各自的 endpoint，见 `Harness::start_with_bot_token`。
async fn harness_init(_h: &Harness, uid: i64, username: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    signed_init_data(TEST_BOT_TOKEN, uid, username, now)
}

#[tokio::test]
async fn console_requires_the_admin_token() {
    let h = Harness::start().await;
    assert_eq!(h.call("GET", "/api/admin/overview", None, None).await.0, 401);
    assert_eq!(h.call("GET", "/api/admin/overview", None, Some("wrong")).await.0, 401);
    assert_eq!(h.call("POST", "/api/admin/takedown", Some(json!({"target": "@x", "reason": "r"})), None).await.0, 401);

    let (status, body) = h.admin("GET", "/api/admin/overview", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["metrics"]["total_peers"].as_u64().unwrap() > 0);
    assert!(body["finance"]["pending_ad_reviews"].is_number());
}

#[tokio::test]
async fn overview_exposes_ingest_stage_and_publish_metrics() {
    let h = Harness::start().await;
    let (status, body) = h.admin("GET", "/api/admin/overview", None).await;
    assert_eq!(status, 200, "{body}");
    let metrics = &body["metrics"];
    let ingest = &metrics["ingest"];
    assert!(ingest.is_object(), "ingest metrics block missing: {body}");
    assert!(
        ingest["docs_received"].as_u64().unwrap_or(0) > 0,
        "seeded ingest should produce arrival metrics: {ingest}"
    );
    assert!(ingest["docs_searchable"].as_u64().unwrap_or(0) > 0);
    assert!(
        ingest["processor"]["docs_processed"].as_u64().unwrap_or(0) > 0,
        "D04 DocProcessor stage metrics missing: {ingest}"
    );
    assert!(ingest["processor"]["annotations_produced"].as_u64().unwrap_or(0) > 0);
    assert!(ingest["recent_time_to_search_ms"].is_array());
    assert!(ingest["recent_publishes"].is_array());
    assert!(metrics.get("active_publish_lock").is_some());
    assert!(metrics.get("crawl_indexed").is_some());
    assert!(
        metrics.get("side_effect").is_some(),
        "E02 side effect queue metrics missing: {body}"
    );
    assert!(
        body["index_catalog"]["failures"].is_u64(),
        "B01 local catalog persist health missing: {body}"
    );
    assert!(
        body["search_runtime"]["embedding_pool"].is_object(),
        "B05 search runtime metrics missing: {body}"
    );
    let (status, analytics) = h.admin("GET", "/api/admin/analytics?days=7", None).await;
    assert_eq!(status, 200, "{analytics}");
    assert!(analytics["funnel"]["served"].is_u64(), "C02 funnel missing: {analytics}");
    assert!(analytics["funnel"]["impression"].is_u64());
    assert!(analytics["funnel"]["click"].is_u64());

    // 同一公开指标视图可在 /api/metrics 读取（运维脚本不依赖管理令牌）。
    let (status, public) = h.call("GET", "/api/metrics", None, None).await;
    assert_eq!(status, 200, "{public}");
    assert!(public["ingest"]["docs_searchable"].as_u64().unwrap_or(0) > 0);
    assert!(public["side_effect"].is_object(), "public side_effect metrics missing: {public}");
    assert!(
        public["index_catalog"]["failures"].is_u64(),
        "B01 local catalog persist health missing from public metrics: {public}"
    );
    assert!(
        public["search_runtime"]["remote_leaf_pool"].is_object(),
        "B05 search runtime metrics missing from public metrics: {public}"
    );
    assert!(
        public["discovery_runtime"].is_object(),
        "C04 discovery runtime metrics missing from public metrics: {public}"
    );
}

#[tokio::test]
async fn analytics_funnel_keeps_surface_and_event_semantics_separate() {
    let h = Harness::start().await;
    let base = || TrafficEvent {
        occurred_at: Some(chrono::Utc::now()),
        received_at: Some(chrono::Utc::now()),
        ..TrafficEvent::default()
    };
    let mut ad_impression = TrafficEvent {
        event_type: TRAFFIC_EVENT_IMPRESSION.to_string(),
        surface: "search".to_string(),
        target_kind: "ad_order".to_string(),
        order_id: Some(9),
        ..base()
    };
    ad_impression.campaign_id = None;
    let ad_click = TrafficEvent {
        event_type: TRAFFIC_EVENT_AD_CLICK.to_string(),
        surface: "redirect".to_string(),
        target_kind: "ad_order".to_string(),
        order_id: Some(9),
        ..base()
    };
    let events = vec![
        TrafficEvent {
            event_type: TRAFFIC_EVENT_SERVED.to_string(),
            surface: "search_results".to_string(),
            target_kind: "doc".to_string(),
            target_ref: "doc-1".to_string(),
            ..base()
        },
        TrafficEvent {
            event_type: TRAFFIC_EVENT_IMPRESSION.to_string(),
            surface: "search_results".to_string(),
            target_kind: "doc".to_string(),
            target_ref: "doc-1".to_string(),
            ..base()
        },
        ad_impression,
        TrafficEvent {
            event_type: TRAFFIC_EVENT_CLICK.to_string(),
            surface: "search_callback".to_string(),
            ..base()
        },
        TrafficEvent {
            event_type: TRAFFIC_EVENT_INLINE_CHOSEN.to_string(),
            surface: "inline_query".to_string(),
            target_kind: "doc".to_string(),
            target_ref: "doc-1".to_string(),
            ..base()
        },
        TrafficEvent {
            event_type: TRAFFIC_EVENT_MINAPP_LIKE.to_string(),
            surface: "miniapp_like".to_string(),
            target_kind: "doc".to_string(),
            target_ref: "doc-1".to_string(),
            ..base()
        },
        TrafficEvent {
            event_type: TRAFFIC_EVENT_MINAPP_RESULT_OPEN.to_string(),
            surface: "miniapp_result".to_string(),
            target_kind: "doc".to_string(),
            target_ref: "doc-1".to_string(),
            ..base()
        },
        ad_click,
        TrafficEvent {
            event_type: TRAFFIC_EVENT_BOT_START.to_string(),
            surface: "deep_link".to_string(),
            ..base()
        },
    ];
    h.storage.record_traffic_events(&events).await.unwrap();

    let (status, body) = h.admin("GET", "/api/admin/analytics?days=7", None).await;
    assert_eq!(status, 200, "{body}");
    let f = &body["funnel"];
    assert_eq!(f["served"], 1, "{f}");
    assert_eq!(f["impression"], 1, "{f}");
    assert_eq!(f["click"], 0, "search_callback must not count as result click: {f}");
    assert_eq!(f["click_observable"], false);
    assert!(f["click_rate"].is_null());
    assert_eq!(f["inline_chosen"], 1);
    assert_eq!(f["miniapp_like"], 1);
    assert_eq!(f["miniapp_result_open"], 1);
    assert_eq!(f["click"], 0, "miniapp_result_open must not enter natural click rate");
    assert_eq!(f["ad_click"], 1);
    assert_eq!(f["deep_link_click"], 1);
    assert_eq!(f["ads"]["impressions"], 1);
    assert_eq!(f["ads"]["clicks"], 1);
    assert!((f["ads"]["click_rate"].as_f64().unwrap() - 1.0).abs() < 1e-9);

    let surfaces = f["surfaces"].as_array().expect("surface breakdown");
    let by = |name: &str| surfaces.iter().find(|s| s["surface"] == name).unwrap();
    assert_eq!(by("search_results")["impressions"], 1);
    assert_eq!(by("search_results")["clicks"], 0);
    assert_eq!(by("search")["impressions"], 1);
    assert_eq!(by("search_callback")["clicks"], 1);
    assert_eq!(by("inline_query")["inline_chosen"], 1);
    assert_eq!(by("miniapp_like")["miniapp_like"], 1);
    assert_eq!(by("miniapp_result")["miniapp_result_opens"], 1);
    assert_eq!(by("miniapp_result")["clicks"], 0);
    assert_eq!(by("redirect")["ad_clicks"], 1);
    assert_eq!(by("deep_link")["bot_starts"], 1);
}

#[tokio::test]
async fn webapp_like_records_miniapp_like_semantics_not_click() {
    let _ = sousou_bootstrap::ensure_tls_provider();
    let token = "123456:TEST-bot-token";
    let mut config = AppConfig::from_env();
    config.bot_endpoints = vec![BotEndpointConfig {
        token: token.to_string(),
        username: "sousou_test_bot".to_string(),
        profile_mode: BotProfileMode::FullAccess,
        companion_bot_username: None,
    }];
    config.database_url = None;
    config.admin_api_token = TOKEN.into();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let app = build_admin_router(AdminState {
        config,
        engine: engine.clone(),
        crawler,
        payment: None,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let base = format!("http://{addr}");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let init = signed_init_data(token, 8810, "like_user", now);
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/search/like"))
        .header("x-telegram-init-data", &init)
        .json(&json!({"doc_id": "doc-like-1", "doc_kind": "video"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let events = storage.list_traffic_events(None, None, 20).await.unwrap();
    assert!(events.iter().any(|e| {
        e.event_type == TRAFFIC_EVENT_MINAPP_LIKE
            && e.surface == "miniapp_like"
            && e.target_ref == "doc-like-1"
    }), "like must be recorded as miniapp_like: {events:?}");
    assert!(!events.iter().any(|e| e.event_type == TRAFFIC_EVENT_CLICK),
        "like must not be stored as generic click: {events:?}");
}

#[tokio::test]
async fn manual_adjustments_are_validated_idempotent_and_ledgered() {
    let h = Harness::start().await;
    let credit = json!({"balance": "ad", "amount_cents": 500, "memo": "offline USDT", "request_id": "req-1"});
    let (status, body) = h.admin("POST", "/api/admin/wallets/6001/adjust", Some(credit.clone())).await;
    assert_eq!(status, 200, "{body}");
    h.admin("POST", "/api/admin/wallets/6001/adjust", Some(credit)).await;
    assert_eq!(h.storage.get_wallet(6001).await.unwrap().ad_balance_cents, 500, "double submit applied once");

    let (status, body) = h
        .admin("POST", "/api/admin/wallets/6001/adjust", Some(json!({"balance": "ad", "amount_cents": -600, "memo": "x"})))
        .await;
    assert_eq!((status, body["available_cents"].as_i64()), (409, Some(500)));
    let (status, _) = h
        .admin("POST", "/api/admin/wallets/6001/adjust", Some(json!({"balance": "ad", "amount_cents": 100, "memo": "  "})))
        .await;
    assert_eq!(status, 400, "memo required");
    let (status, _) = h
        .admin("POST", "/api/admin/wallets/6001/adjust", Some(json!({"balance": "ad", "amount_cents": 0, "memo": "zero"})))
        .await;
    assert_eq!(status, 400);

    let (_, detail) = h.admin("GET", "/api/admin/wallets/6001", None).await;
    assert_eq!(detail["wallet"]["ad_balance_cents"], 500);
    assert_eq!(detail["transactions"].as_array().unwrap().len(), 1);
    assert_eq!(detail["transactions"][0]["tx_kind"], "admin_credit");
}

#[tokio::test]
async fn withdrawals_are_reviewed_once() {
    let h = Harness::start().await;
    h.storage.adjust_wallet(7001, BalanceKind::Earning, 2_000, "seed-7001", "seed").await.unwrap();
    let a = h.storage.create_withdrawal(7001, 1_200, "TRC20", "TXYZopYRdj2D9XRtbG411XZZ3kM5VkAeBf").await.unwrap();
    let b = h.storage.create_withdrawal(7001, 800, "TRC20", "TXYZopYRdj2D9XRtbG411XZZ3kM5VkAeBf").await.unwrap();

    // The demo seed carries its own pending withdrawals, so count only this user's.
    let (_, pending) = h.admin("GET", "/api/admin/withdrawals?status=pending", None).await;
    let mine: Vec<&Value> = pending.as_array().unwrap().iter().filter(|w| w["tg_user_id"] == 7001).collect();
    assert_eq!(mine.len(), 2);
    let seeded: i64 = pending.as_array().unwrap().iter().filter(|w| w["tg_user_id"] != 7001).map(|w| w["amount_cents"].as_i64().unwrap()).sum();
    let (_, overview) = h.admin("GET", "/api/admin/overview", None).await;
    assert_eq!(overview["finance"]["pending_withdrawal_cents"], 2_000 + seeded);

    // X-7：高危资金操作需要二次确认——先领一次性 confirm_token（绑定 kind/id）。
    let (status, issued) = h.admin("POST", &format!("/api/admin/withdrawals/{}/confirm-token", a.id), None).await;
    assert_eq!(status, 200);
    let token = issued["confirm_token"].as_str().expect("confirm_token").to_string();
    // 没有 token → 被拒（400 统一文案，缺字段也走 consume_confirm_token 的判空分支）
    assert_eq!(h.admin("POST", &format!("/api/admin/withdrawals/{}/paid", a.id), Some(json!({"payout_tx_hash": ""}))).await.0, 400);
    // 空 hash 但带 token：token 先被消费 → 400
    assert_eq!(h.admin("POST", &format!("/api/admin/withdrawals/{}/paid", a.id), Some(json!({"payout_tx_hash": "", "confirm_token": token}))).await.0, 400);
    // 重新领 token（上一枚已消费）
    let (_, issued) = h.admin("POST", &format!("/api/admin/withdrawals/{}/confirm-token", a.id), None).await;
    let token = issued["confirm_token"].as_str().unwrap().to_string();
    let (status, paid) = h
        .admin("POST", &format!("/api/admin/withdrawals/{}/paid", a.id), Some(json!({"payout_tx_hash": "abc123", "confirm_token": token})))
        .await;
    assert_eq!((status, paid["status"].as_str()), (200, Some("paid")));
    // 已支付后再次打款：新 token 也救不了（404）
    let (_, issued) = h.admin("POST", &format!("/api/admin/withdrawals/{}/confirm-token", a.id), None).await;
    let token = issued["confirm_token"].as_str().unwrap().to_string();
    assert_eq!(h.admin("POST", &format!("/api/admin/withdrawals/{}/paid", a.id), Some(json!({"payout_tx_hash": "again", "confirm_token": token}))).await.0, 404);
    // 重放：同一枚 token 再用一次 → 400（一次性消费）
    let (status, _) = h.admin("POST", &format!("/api/admin/withdrawals/{}/paid", a.id), Some(json!({"payout_tx_hash": "again", "confirm_token": token}))).await;
    assert_eq!(status, 400, "consumed confirm_token must not be replayable");

    let (status, _) = h
        .admin("POST", &format!("/api/admin/withdrawals/{}/reject", b.id), Some(json!({"reason": "wrong chain"})))
        .await;
    assert_eq!(status, 200);
    assert_eq!(h.storage.get_wallet(7001).await.unwrap().earning_balance_cents, 800, "rejected amount refunded");
}

#[tokio::test]
async fn report_takedown_removes_peer_from_search() {
    let h = Harness::start().await;
    let search = || async {
        h.engine
            .search(SearchRequest {
                raw_query: "ssni888".into(),
                bot_profile: BotProfileMode::FullAccess,
                ..Default::default()
            })
            .await
            .unwrap()
    };
    assert!(search().await.hits.iter().any(|hit| hit.document.peer_id == 2001), "seed peer is searchable");

    let report_id = h.storage.create_report(Some(42), "https://t.me/hd_cinema_archive", "piracy").await.unwrap();
    let (_, open) = h.admin("GET", "/api/admin/reports", None).await;
    assert!(open["items"].as_array().unwrap().iter().any(|r| r["id"] == report_id));

    let (status, body) = h
        .admin("POST", &format!("/api/admin/reports/{report_id}/resolve"), Some(json!({"action": "takedown", "note": "confirmed"})))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["report"]["status"], "resolved");
    assert!(body["takedown"]["removed_documents"].as_u64().unwrap() >= 2);

    assert!(!search().await.hits.iter().any(|hit| hit.document.peer_id == 2001), "taken-down peer must vanish");
    assert!(h.storage.get_document("msg:2001:888").await.unwrap().is_none());
    let (_, peers) = h.admin("GET", "/api/admin/peers?q=hd_cinema", None).await;
    assert_eq!(peers[0]["status"], "hidden");
    assert_eq!(peers[0]["doc_count"], 0);

    // Single-message takedown by link, and pre-emptive username block for unknown peers.
    let (status, body) = h
        .admin("POST", "/api/admin/takedown", Some(json!({"target": "https://t.me/repost_clone_mirror/102", "reason": "dmca"})))
        .await;
    assert_eq!((status, body["doc_id"].as_str()), (200, Some("msg:2003:102")));
    let (status, body) = h
        .admin("POST", "/api/admin/takedown", Some(json!({"target": "@never_seen_chan", "reason": "scam"})))
        .await;
    assert_eq!((status, body["scope"].as_str()), (200, Some("username_rule")));
    assert!(h.storage.is_peer_blacklisted(0, Some("never_seen_chan")).await.unwrap());
    assert_eq!(h.admin("POST", "/api/admin/takedown", Some(json!({"target": "@x y", "reason": "r"}))).await.0, 400);
}

#[tokio::test]
async fn weights_are_validated_and_persisted() {
    let h = Harness::start().await;
    // X-5: reading the weights requires the admin token, anonymous reads are rejected.
    assert_eq!(h.call("GET", "/api/weights", None, None).await.0, 401);
    let (_, mut weights) = h.admin("GET", "/api/weights", None).await;
    weights["bm25_weight"] = json!(-1.0);
    assert_eq!(h.call("PUT", "/api/weights", Some(weights.clone()), Some(TOKEN)).await.0, 400);
    weights["bm25_weight"] = json!(0.55);
    assert_eq!(h.call("PUT", "/api/weights", Some(weights.clone()), None).await.0, 401);
    let (status, body) = h.call("PUT", "/api/weights", Some(weights), Some(TOKEN)).await;
    assert_eq!((status, body["persisted"].as_bool()), (200, Some(true)));

    // A fresh engine on the same storage (i.e. after a restart) restores them.
    let restarted = SearchEngine::new_in_memory(h.storage.clone()).await.unwrap();
    assert!(restarted.load_persisted_weights().await.unwrap());
    assert_eq!(restarted.weights.read().bm25_weight, 0.55);
}

#[tokio::test]
async fn usdt_webhook_validates_and_dedupes() {
    let h = Harness::start().await;
    let hook = |amount: i64, secret: &str| {
        json!({"secret": secret, "tx_hash": "tx-abc", "tg_user_id": 8001, "amount_usdt_cents": amount, "chain": "TRC20"})
    };
    assert_eq!(h.call("POST", "/api/payments/usdt-webhook", Some(hook(500, "nope")), None).await.0, 401);
    assert_eq!(h.call("POST", "/api/payments/usdt-webhook", Some(hook(-500, HOOK_SECRET)), None).await.0, 400);
    assert_eq!(h.call("POST", "/api/payments/usdt-webhook", Some(hook(500, HOOK_SECRET)), None).await.0, 200);
    assert_eq!(h.call("POST", "/api/payments/usdt-webhook", Some(hook(500, HOOK_SECRET)), None).await.0, 200);
    assert_eq!(h.storage.get_wallet(8001).await.unwrap().ad_balance_cents, 500, "replayed tx credited once");
}

#[tokio::test]
async fn rereview_starts_with_or_without_options_and_records_them() {
    let h = Harness::start().await;
    // The keywords page posts without a body; the content page sends options.
    let (status, body) = h.call("POST", "/api/admin/curation/rereview", None, Some(TOKEN)).await;
    assert_eq!(status, 200, "{body}");
    let mut done = false;
    for _ in 0..100 {
        let (_, log) = h.call("GET", "/api/admin/audit?limit=20", None, Some(TOKEN)).await;
        if log.as_array().unwrap().iter().any(|e| e["action"] == "curation.rereview.done") {
            done = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(done, "first pass finished");
    // Scripts often send a JSON content type with no body at all.
    let raw = h
        .http
        .post(format!("{}/api/admin/curation/rereview", h.base))
        .header("x-admin-token", TOKEN)
        .header("content-type", "application/json")
        .send()
        .await
        .unwrap();
    assert!(matches!(raw.status().as_u16(), 200 | 409), "empty JSON body is accepted: {}", raw.status());
    for _ in 0..100 {
        let (_, log) = h.call("GET", "/api/admin/audit?limit=50", None, Some(TOKEN)).await;
        let n = log.as_array().unwrap().iter().filter(|e| e["action"] == "curation.rereview.done").count();
        if n >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let (status, body) = h.call("POST", "/api/admin/curation/rereview", Some(json!({ "fresh_ai": true })), Some(TOKEN)).await;
    assert_eq!(status, 200, "{body}");
    let (_, log) = h.call("GET", "/api/admin/audit?limit=20", None, Some(TOKEN)).await;
    let starts: Vec<&Value> = log.as_array().unwrap().iter().filter(|e| e["action"] == "curation.rereview.start").collect();
    assert!(starts.iter().any(|e| e["detail"]["fresh_ai"] == true), "{starts:?}");
    assert!(starts.iter().any(|e| e["detail"]["fresh_ai"] == false), "{starts:?}");
}

#[tokio::test]
async fn pasted_seed_lists_are_queued_once_as_ordinary_discoveries() {
    let h = Harness::start().await;
    let text = "https://cn.tgstat.com/channel/@seed_alpha 1.2万\nhttps://t.me/seed_beta\n@seed_gamma t.me/joinchat/AAAAAAAAAAAA";
    let (status, body) = h.call("POST", "/api/admin/seeds", Some(json!({ "text": text, "source": "tgstat" })), Some(TOKEN)).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!((body["found"].as_u64(), body["queued"].as_u64()), (Some(3), Some(3)), "{body}");
    // Importing the same list again queues nothing new.
    let (_, again) = h.call("POST", "/api/admin/seeds", Some(json!({ "text": text })), Some(TOKEN)).await;
    assert_eq!(again["queued"].as_u64(), Some(0), "{again}");
    // A seed can't pose as a trusted source (which would skip the size gate).
    let (_, posing) = h.call("POST", "/api/admin/seeds", Some(json!({ "text": "@seed_delta", "source": "admin" })), Some(TOKEN)).await;
    assert_eq!(posing["source"], "seed", "{posing}");
    let subs = h.storage.list_submissions(100).await.unwrap();
    let alpha = subs.iter().find(|(_, t, _)| t.target == "@seed_alpha").expect("queued");
    assert_eq!(alpha.1.source, "tgstat");
}

#[tokio::test]
async fn dimensions_roundtrip_through_admin_api() {
    let h = Harness::start().await;

    // Public read starts empty in the in-memory backend.
    let (status, body) = h.call("GET", "/api/dimensions", None, None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["facets"].as_array().unwrap().is_empty());

    // Unauthenticated admin writes are rejected.
    let (status, _) = h
        .call(
            "POST",
            "/api/admin/facets",
            Some(json!({"vertical":"video","key":"kind","code":"photo","label":"图片"})),
            None,
        )
        .await;
    assert_eq!(status, 401);

    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/facets",
            Some(json!({"vertical":"video","key":"kind","code":"video","label":"视频","sort":10})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    // Upsert by (vertical, key, code) updates in place instead of duplicating.
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/facets",
            Some(json!({"vertical":"video","key":"kind","code":"video","label":"视频 2","sort":11})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["facet"]["label"], "视频 2");

    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/quick-filters",
            Some(json!({"vertical":"video","facet_key":"video","code":"long","label":"长片"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = h
        .admin("POST", "/api/admin/categories", Some(json!({"slug":"video","name":"视频","vertical":"video"})))
        .await;
    assert_eq!(status, 200, "{body}");

    let (status, body) = h.call("GET", "/api/dimensions?vertical=video", None, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["facets"].as_array().unwrap().len(), 1);
    assert_eq!(body["facets"][0]["label"], "视频 2");
    assert_eq!(body["quick_filters"].as_array().unwrap().len(), 1);
    assert_eq!(body["categories"].as_array().unwrap().len(), 1);

    // Another vertical never sees the video rows.
    let (status, body) = h.call("GET", "/api/dimensions?vertical=generic", None, None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["facets"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn keyword_targets_roundtrip_and_count_searches() {
    let h = Harness::start().await;

    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/target-keywords",
            Some(json!({"title":"量子计算","money_cents":500,"enabled":true})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let kid = body["keyword"]["id"].as_i64().unwrap();

    // Upsert target by keyword_id
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/keyword-targets",
            Some(json!({"keyword_id": kid, "peer_id": 1001, "sort": 50})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let tid = body["target"]["id"].as_i64().unwrap();

    // Upsert same (keyword, peer) updates in place, resolving keyword by title
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/keyword-targets",
            Some(json!({"keyword": "量子计算", "peer_id": 1001, "sort": 80,
                        "paid_until": "2099-01-01T00:00:00Z"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["target"]["sort"], 80);
    assert_eq!(body["target"]["id"], tid);

    let (status, body) = h.admin("GET", "/api/admin/keyword-targets?keyword=量子计算", None).await;
    assert_eq!(status, 200, "{body}");
    let targets = body["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0]["sort"], 80);

    // An exact-keyword search bumps `sea` and succeeds.
    let (status, body) = h
        .call("POST", "/api/search/explain", Some(json!({"query": "量子计算"})), None)
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, body) = h.admin("GET", "/api/admin/target-keywords", None).await;
    assert_eq!(body["keywords"][0]["sea"], 1);

    // Delete is idempotent-ish: second delete is 404.
    let (status, _) = h
        .admin("DELETE", &format!("/api/admin/keyword-targets/{tid}"), None)
        .await;
    assert_eq!(status, 200);
    let (status, _) = h
        .admin("DELETE", &format!("/api/admin/keyword-targets/{tid}"), None)
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn discovery_links_are_recorded_without_harvesting_by_default() {
    let h = Harness::start().await;

    // Recording links never harvests while the switch is off (default).
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/discovery/links",
            Some(json!({"links": [
                {"keyword":"ai", "source":"aggregate", "username":"@alpha_chan", "title":"Alpha", "member_count":1200},
                {"keyword":"ai", "source":"aggregate", "username":"beta_group", "member_count":30, "kind":"group"}
            ]})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["recorded"], 2);
    assert_eq!(body["queued"], 0);

    let (status, body) = h.admin("GET", "/api/admin/discovery/links?state=pending", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["links"].as_array().unwrap().len(), 2);

    // Same (keyword, source, username) updates in place instead of duplicating.
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/discovery/links",
            Some(json!({"links": [{"keyword":"ai", "source":"aggregate", "username":"alpha_chan", "title":"Alpha 2"}]})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["recorded"], 0);
    let (_, body) = h.admin("GET", "/api/admin/discovery/links?state=pending", None).await;
    assert_eq!(body["links"].as_array().unwrap().len(), 2);

    // Manual harvest is refused while the switch is off.
    let (status, _) = h.admin("POST", "/api/admin/discovery/harvest", None).await;
    assert_eq!(status, 400);

    // With harvest explicitly on, pending links are moved into the crawl queue.
    let (recorded, queued) =
        sousou_crawler::record_and_maybe_harvest(&*h.storage, &[], 50, true)
            .await
            .unwrap();
    assert_eq!(recorded, 0);
    assert_eq!(queued, 2);
    let (_, task) = h
        .storage
        .claim_crawl_task_for_node("test-node", 300)
        .await
        .unwrap()
        .expect("queued crawl task");
    assert!(task.target.starts_with('@'));
    // D01：候选转采集任务保留来源与元数据，不再统一改写成 "discovery"。
    assert_eq!(task.source, "aggregate");
    assert_eq!(task.meta.keyword.as_deref(), Some("ai"));
    assert!(task.meta.discovery_link_id.is_some());

    // Once queued, a second harvest finds nothing pending.
    let (_, queued_again) =
        sousou_crawler::record_and_maybe_harvest(&*h.storage, &[], 50, true)
            .await
            .unwrap();
    assert_eq!(queued_again, 0);
}

#[tokio::test]
async fn discovery_sources_config_is_validated_and_exposed_to_admin() {
    let h = Harness::start().await;

    let (status, body) = h.admin("GET", "/api/admin/discovery/sources", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["config"]["enabled"], false);
    let available = body["available"].as_array().expect("available adapters");
    assert!(available
        .iter()
        .any(|v| v["kind"] == "keyword_collect" && v["keyword_driven"] == true));
    assert!(available
        .iter()
        .any(|v| v["kind"] == "third_party_bot" && v["keyword_driven"] == true));
    assert!(available
        .iter()
        .any(|v| v["kind"] == "snowball_message" && v["keyword_driven"] == false));

    // 未知适配器 / 非法周期在保存前拒绝。
    let (status, _) = h
        .admin(
            "POST",
            "/api/admin/discovery/sources",
            Some(json!({
                "enabled": true,
                "sources": [{"kind": "not_a_source", "target": "@x", "enabled": true}]
            })),
        )
        .await;
    assert_eq!(status, 400);
    let (status, _) = h
        .admin(
            "POST",
            "/api/admin/discovery/sources",
            Some(json!({"enabled": true, "interval_secs": 5})),
        )
        .await;
    assert_eq!(status, 400);

    // 合法配置可保存并回读。
    let cfg = json!({
        "enabled": false,
        "interval_secs": 600,
        "seed_keywords": ["ai 工具"],
        "sources": [{
            "kind": "third_party_bot",
            "provider": "demo_bot",
            "target": "@demo_bot",
            "enabled": true,
            "options": {"max_pages": 1, "reply_timeout_secs": 10}
        }]
    });
    let (status, body) = h
        .admin("POST", "/api/admin/discovery/sources", Some(cfg))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["config"]["interval_secs"], 600);
    assert_eq!(body["config"]["sources"][0]["kind"], "third_party_bot");
    assert_eq!(body["config"]["sources"][0]["target"], "@demo_bot");

    // 单关键词手动执行：没有健康 executor 时 fail-open（错误计数，不写候选）。
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/discovery/run",
            Some(json!({"keyword": "ai 工具"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["summary"]["keywords"], 1);
    assert_eq!(body["summary"]["recorded"], 0);
    assert!(body["summary"]["errors"].as_u64().unwrap() >= 1);
}

#[tokio::test]
async fn menu_rankings_and_agent_roundtrip() {
    let h = Harness::start().await;

    // 2) 菜单 = 品牌（契约 §5）：menus CRUD + BOT 绑定 + draft/publish/rollback + lint gate。
    let (status, body) = h.call("GET", "/api/menu", None, None).await;
    assert_eq!(status, 200, "{body}");
    // §11 步骤 6：MenuDoc 页面树已删，`/api/menu` 只暴露品牌 + 主页单层按钮表。
    assert!(body.get("menu_doc").is_none(), "MenuDoc 页面树已删（§11 步骤 6）");
    assert!(body["brand"].is_object(), "{body}");
    assert!(body["home_buttons"].as_array().unwrap().is_empty(), "{body}");

    let now = chrono::Utc::now();
    let system_bot = BotInstance {
        bot_username: "menu_test_bot".into(),
        bot_id: Some(900001),
        owner_tg_uid: None,
        bot_name: "菜单测试助手".into(),
        token_cipher: "v1:x".into(),
        token_masked: "900001:***".into(),
        profile_mode: BotProfileMode::FullAccess,
        companion_bot_username: None,
        parent_bot_username: None,
        is_active: true,
        profile_aligned: true,
        profile_drift: vec![],
        revenue_enabled: true,
        last_profile_check_at: None,
        last_seen_at: None,
        total_queries: 0,
        created_at: now,
        updated_at: now,
    };
    h.storage.upsert_bot_instance(&system_bot).await.unwrap();

    // 菜单 = 品牌（契约 §5）：`/api/admin/menus` 系列 + `/{username}/menu` 绑定。
    let (status, body) = h.admin("GET", "/api/admin/menus", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["menus"].is_array(), "{body}");

    let (status, body) = h
        .admin("POST", "/api/admin/menus", Some(json!({ "brand_name": "菜单测试品牌" })))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["menu"]["brand_name"], "菜单测试品牌", "{body}");
    let menu_id = body["menu"]["id"].as_i64().expect("menu id");

    // 系统 BOT 绑定菜单。
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/bot-instances/menu_test_bot/menu",
            Some(json!({ "menu_id": menu_id })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["menu_id"], menu_id, "{body}");
    assert_eq!(body["username"], "menu_test_bot");

    // 命令目录（§13.3 左列）：代码注册表的只读投影。28 条命令 + 每条有 flow+steps。
    let (status, body) = h.admin("GET", "/api/admin/commands", None).await;
    assert_eq!(status, 200, "{body}");
    let cmds = body["commands"].as_array().expect("commands array");
    assert_eq!(cmds.len(), 28, "{body}");
    assert!(cmds.iter().any(|c| c["name"] == "help" && c["scope"] == "bot"), "{body}");
    assert!(cmds.iter().all(|c| c["steps"].as_array().is_some_and(|s| !s.is_empty())), "{body}");

    // 编排快照（§13.3）：三张表 + 快照 + 品牌都在。
    let (status, body) = h
        .admin("GET", &format!("/api/admin/menus/{menu_id}"), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body["overrides"].as_array().unwrap().is_empty(), "{body}");
    assert!(body["nav_buttons"].as_array().unwrap().is_empty(), "{body}");
    assert!(body["entries"].as_array().unwrap().is_empty(), "{body}");
    assert!(body["start_flow"].as_array().unwrap().is_empty(), "{body}");
    assert!(body["revisions"].as_array().unwrap().is_empty(), "{body}");
    assert!(body["bound_bots"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b == "menu_test_bot"), "{body}");
    assert!(body.get("default_doc").is_none(), "menu API must not expose code-generated default docs");
    assert!(body.get("draft_doc").is_none(), "旧 MenuDoc 草稿已在 §11 步骤 6/8 删除");

    // 覆盖键校验（§6 约束 15）：对不上代码里的 step / button → 400 拒绝。
    let (status, body) = h
        .admin(
            "PUT",
            &format!("/api/admin/menus/{menu_id}/overrides"),
            Some(json!({ "target_kind": "button", "target_id": "no-such-button", "field": "label", "value": "改" })),
        )
        .await;
    assert_eq!(status, 400, "{body}");

    // 合法覆盖：`command/help` 的 description（命令在注册表里）。
    let (status, body) = h
        .admin(
            "PUT",
            &format!("/api/admin/menus/{menu_id}/overrides"),
            Some(json!({ "target_kind": "command", "target_id": "help", "field": "description", "value": "自定义帮助" })),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    // 导航按钮（§13.3）：新增 home 按钮 → 列出 → PATCH → DELETE。
    let (status, body) = h
        .admin(
            "POST",
            &format!("/api/admin/menus/{menu_id}/nav-buttons"),
            Some(json!({ "owner_kind": "home", "binding_kind": "command", "binding_ref": "help", "label": "帮助", "sort": 1 })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let nav_id = body["id"].as_i64().expect("nav id");
    let (_, body) = h
        .admin("GET", &format!("/api/admin/menus/{menu_id}"), None)
        .await;
    assert_eq!(body["nav_buttons"].as_array().unwrap().len(), 1, "{body}");
    let (status, body) = h
        .admin(
            "PATCH",
            &format!("/api/admin/menus/{menu_id}/nav-buttons/{nav_id}"),
            Some(json!({ "label": "帮助中心" })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, body) = h
        .admin("GET", &format!("/api/admin/menus/{menu_id}"), None)
        .await;
    assert_eq!(body["nav_buttons"][0]["label"], "帮助中心", "{body}");

    // 入口：start_flow 合法（[welcome, command(help)]）→ 200；非法（welcome 不在最前）→ 400。
    let (status, body) = h
        .admin(
            "PUT",
            &format!("/api/admin/menus/{menu_id}/entries/start_flow"),
            Some(json!({ "ref": serde_json::to_string(&vec![
                json!({"kind": "welcome"}),
                json!({"kind": "command", "command": "help"}),
            ]).unwrap() })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, body) = h
        .admin("GET", &format!("/api/admin/menus/{menu_id}"), None)
        .await;
    assert_eq!(body["start_flow"].as_array().unwrap().len(), 2, "{body}");
    let (status, body) = h
        .admin(
            "PUT",
            &format!("/api/admin/menus/{menu_id}/entries/start_flow"),
            Some(json!({ "ref": serde_json::to_string(&vec![
                json!({"kind": "command", "command": "help"}),
                json!({"kind": "welcome"}),
            ]).unwrap() })),
        )
        .await;
    assert_eq!(status, 400, "{body}");

    // 发布：把三张表当前值拍成快照（§5）。发布前校验覆盖键（§6 约束 15）。
    let (status, body) = h
        .admin("POST", &format!("/api/admin/menus/{menu_id}/publish"), Some(json!({ "note": "首版" })))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["version_no"], 1, "{body}");
    let rev1 = body["revision"]["id"].as_i64().expect("revision id");

    // 第二次发布（改一条覆盖后再拍快照）。
    let (status, body) = h
        .admin(
            "PUT",
            &format!("/api/admin/menus/{menu_id}/overrides"),
            Some(json!({ "target_kind": "command", "target_id": "help", "field": "description", "value": "第二版" })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = h
        .admin("POST", &format!("/api/admin/menus/{menu_id}/publish"), Some(json!({ "note": "第二版" })))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["version_no"], 2, "{body}");

    // 回滚到 v1 的快照：把快照里的三张表写回当前值 + 追加新快照。
    let (status, body) = h
        .admin(
            "POST",
            &format!("/api/admin/menus/{menu_id}/rollback"),
            Some(json!({ "revision_id": rev1, "note": "回滚" })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, body) = h
        .admin("GET", &format!("/api/admin/menus/{menu_id}"), None)
        .await;
    let overrides = body["overrides"].as_array().unwrap();
    assert_eq!(overrides.len(), 1, "{body}");
    assert_eq!(overrides[0]["value"], "自定义帮助", "{body}");

    // 历史版本 3 条（v1、v2、回滚追加的快照）。
    let (status, body) = h
        .admin("GET", &format!("/api/admin/menus/{menu_id}/revisions"), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["revisions"].as_array().unwrap().len(), 3, "{body}");

    // 预览（§13.3 新语义）：`menu_id` + `command` + `step?` → 渲染该命令该步。
    let (status, body) = h
        .admin("GET", &format!("/api/admin/menu-preview?menu_id={menu_id}&command=help"), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body["page"].is_object(), "{body}");
    // `scope` 按对象选择器查命令：群组命令（`/warn`）只有 group scope 查得到
    // （2026-12-30 修：之前写死 Bot，群组/频道命令一律 command_not_found）。
    let (status, body) = h
        .admin(
            "GET",
            &format!("/api/admin/menu-preview?menu_id={menu_id}&scope=group&command=warn"),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body["page"].is_object(), "{body}");
    // Choose 步的选项渲染成按钮（手机预览里能看到选项）。
    let (status, body) = h
        .admin(
            "GET",
            &format!("/api/admin/menu-preview?menu_id={menu_id}&command=key&step=tab"),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let rows = body["page"]["rows"].as_array().expect("Choose 步应有选项按钮");
    assert_eq!(rows.len(), 2, "{body}");
    // 不传 command → 渲染 start_flow 首步（root）。
    let (status, body) = h
        .admin("GET", &format!("/api/admin/menu-preview?menu_id={menu_id}"), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["kind"], "root", "{body}");

    // 克隆 BOT 不能单独绑定菜单（跟随父 BOT）。
    let clone = BotInstance {
        bot_username: "menu_clone_bot".into(),
        owner_tg_uid: Some(42),
        parent_bot_username: Some("menu_test_bot".into()),
        ..system_bot.clone()
    };
    h.storage.upsert_bot_instance(&clone).await.unwrap();
    let (status, body) = h.admin("GET", "/api/admin/cloned-bots", None).await;
    assert_eq!(status, 200, "{body}");
    let clone_row = body["instances"].as_array().unwrap().iter().find(|r| r["bot_username"] == "menu_clone_bot").expect("clone row");
    assert_eq!(clone_row["channel_bot"]["username"], "menu_test_bot");
    assert_eq!(clone_row["beneficiary"]["uid"], 42);
    assert_eq!(clone_row["bot"]["username"], "menu_clone_bot");

    // 克隆 BOT 的菜单跟随父 BOT：不能单独绑定。
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/bot-instances/menu_clone_bot/menu",
            Some(json!({ "menu_id": menu_id })),
        )
        .await;
    assert_eq!(status, 400, "{body}");

    // 主 BOT（env 第一个 BOT）不能解绑菜单（400）。`Harness::start` 会清空 env
    // `bot_endpoints`，这里只在有主 BOT 的环境断言。
    let (_, bot_list) = h.admin("GET", "/api/admin/bot-instances", None).await;
    if let Some(main_bot) = bot_list["instances"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["managed_by"] == "env"))
        .and_then(|r| r["bot_username"].as_str())
    {
        let (status, body) = h
            .admin(
                "POST",
                &format!("/api/admin/bot-instances/{main_bot}/menu"),
                Some(json!({ "menu_id": null })),
            )
            .await;
        assert_eq!(status, 400, "主 BOT 不能解绑菜单: {body}");
    }

    // 3) Ranking defs + recompute from peers + public snapshots.
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/rankings",
            Some(json!({"key":"most_active_group","title":"最活跃群","metric":"most_active",
                        "filter":{"branch":"group"},"limit_n":5})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = h.admin("POST", "/api/admin/rankings/recompute", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["recomputed"].as_i64().unwrap_or(0) >= 1, "{body}");
    let (status, body) = h.call("GET", "/api/rankings", None, None).await;
    assert_eq!(status, 200, "{body}");
    let ranked = body["rankings"].as_array().unwrap();
    let target = ranked
        .iter()
        .find(|r| r["def"]["key"] == "most_active_group")
        .expect("ranking def present");
    assert!(target["snapshot"]["items"].is_array());

    // 4) Agent 双节点：心跳注册 / 租约独占 / 非持有者回写被围栏拒绝 / 持有者完成。
    // X-8: agent 端点现在要求 admin token —— 不带 token 必须 401。
    let (status, _) = h
        .call(
            "POST",
            "/api/agent/heartbeat",
            Some(json!({"node_id": "node-noauth", "capabilities": ["tme"]})),
            None,
        )
        .await;
    assert_eq!(status, 401, "agent endpoints must require the admin token (X-8)");
    for node in ["node-1", "node-2"] {
        let (status, body) = h
            .call(
                "POST",
                "/api/agent/heartbeat",
                Some(json!({"node_id": node, "capabilities": ["tme"]})),
                Some(TOKEN),
            )
            .await;
        assert_eq!(status, 200, "{body}");
    }
    let (status, body) = h.admin("GET", "/api/admin/collector/nodes", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["nodes"].as_array().unwrap().len(), 2);

    h.storage
        .enqueue_crawl_task(CrawlTask {
            stage: "shallow".to_string(),
            target: "@agent_target".into(),
            source: "test".into(),
            priority: 99,
            submitted_by: None,
            meta: Default::default(),
        })
        .await
        .unwrap();
    let (status, body) = h
        .call("POST", "/api/agent/tasks/claim", Some(json!({"node_id":"node-1"})), Some(TOKEN))
        .await;
    assert_eq!(status, 200, "{body}");
    let tid = body["task"]["id"].as_i64().unwrap();
    assert_eq!(body["task"]["target"], "@agent_target");
    // 租约在线期间另一节点领不到同一任务。
    let (_, body) = h
        .call("POST", "/api/agent/tasks/claim", Some(json!({"node_id":"node-2"})), Some(TOKEN))
        .await;
    assert!(body["task"].is_null(), "{body}");
    // 缺少 node_id 或非租约持有者回写都会被拒绝。
    let (status, _) = h
        .call(
            "POST",
            &format!("/api/agent/tasks/{tid}/complete"),
            Some(json!({"state":"indexed"})),
            Some(TOKEN),
        )
        .await;
    assert_eq!(status, 400);
    let (status, body) = h
        .call(
            "POST",
            &format!("/api/agent/tasks/{tid}/complete"),
            Some(json!({"node_id":"node-2","state":"indexed"})),
            Some(TOKEN),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    let (status, body) = h
        .call(
            "POST",
            &format!("/api/agent/tasks/{tid}/complete"),
            Some(json!({"node_id":"node-1","state":"indexed"})),
            Some(TOKEN),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    // 任务完成后其他节点无可领取任务。
    let (_, body) = h
        .call("POST", "/api/agent/tasks/claim", Some(json!({"node_id":"node-2"})), Some(TOKEN))
        .await;
    assert!(body["task"].is_null());
}

#[tokio::test]
async fn hot_keywords_count_recent_searches() {
    // X-11: 匿名调用不再计入搜索日志/热搜，所以这里必须带签名 initData 身份。
    let h = Harness::start_with_identity().await;
    let init = harness_init(&h, 8802, "hot_user").await;
    for _ in 0..2 {
        let (status, _) = h
            .explain(&init, json!({"query": "星际穿越"}))
            .await;
        assert_eq!(status, 200);
    }
    // 默认时间窗 = 近三天，并返回五个时间窗选项（今天/近三天/近七天/近一月/近三月）。
    let (status, body) = h.call("GET", "/api/hot-keywords?limit=10", None, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["window"], "3d");
    assert_eq!(body["label"], "近三天");
    assert_eq!(body["windows"].as_array().unwrap().len(), 5);
    // Demo seed logs exist too, so find our query inside the ranking instead of assuming #1.
    let found = body["keywords"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["keyword"] == "星际穿越")
        .expect("searched keyword should be in hot keywords");
    assert_eq!(found["count"], 2);
    assert!(found["adult"].is_boolean());
    assert!(found["trend"].is_string() || found["trend"].is_null());

    // 今天窗口包含刚发生的搜索；昨天窗口不包含。
    let (status, today) = h.call("GET", "/api/hot-keywords?window=today&limit=10", None, None).await;
    assert_eq!(status, 200, "{today}");
    assert!(today["keywords"]
        .as_array()
        .unwrap()
        .iter()
        .any(|k| k["keyword"] == "星际穿越"));
    let (status, yesterday) = h.call("GET", "/api/hot-keywords?window=yesterday&limit=10", None, None).await;
    assert_eq!(status, 200, "{yesterday}");
    assert!(!yesterday["keywords"]
        .as_array()
        .unwrap()
        .iter()
        .any(|k| k["keyword"] == "星际穿越"));

    // 旧参数 days=7 仍可用（映射到近七天）。
    let (status, legacy) = h.call("GET", "/api/hot-keywords?days=7&limit=10", None, None).await;
    assert_eq!(status, 200, "{legacy}");
    assert_eq!(legacy["window"], "7d");
}

#[tokio::test]
async fn explain_search_returns_versioned_cursor_and_retires_page_parameter() {
    let h = Harness::start().await;
    let (status, body) = h
        .call(
            "POST",
            "/api/search/explain",
            Some(json!({
                "query": "高清",
                "sort": "new",
                "page_size": 5,
                "minor_filter": true
            })),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["page_number"], 1);
    assert_eq!(body["page_size"], 5);
    assert!(
        body.get("page").is_none(),
        "page request/response field is retired: {body}"
    );
    if let Some(cursor) = body["next_cursor"].as_str() {
        assert!(
            cursor.starts_with("c1-"),
            "cursor must be versioned: {cursor}"
        );
        let (status, second) = h
            .call(
                "POST",
                "/api/search/explain",
                Some(json!({
                    "query": "高清",
                    "sort": "new",
                    "page_size": 5,
                    "minor_filter": true,
                    "record_search": false,
                    "cursor": cursor
                })),
                None,
            )
            .await;
        assert_eq!(status, 200, "{second}");
        assert_eq!(second["page_number"], 2);
    }
}

#[tokio::test]
async fn webapp_growth_is_empty_without_telegram_init_data() {
    let h = Harness::start().await;
    let (status, body) = h.call("GET", "/api/webapp/growth", None, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["authenticated"], false);
    assert_eq!(body["groups"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn ranking_algorithms_populate_four_boards_and_takedown_persists() {
    let h = Harness::start().await;

    let (status, body) = h.admin("POST", "/api/admin/rankings/recompute", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["recomputed"].as_i64().unwrap_or(0) >= 4, "{body}");
    assert!(body["entries_upserted"].as_i64().unwrap_or(0) >= 1, "{body}");

    let (status, body) = h.call("GET", "/api/rankings", None, None).await;
    assert_eq!(status, 200, "{body}");
    let rankings = body["rankings"].as_array().unwrap();
    let find = |k: &str| rankings.iter().find(|r| r["def"]["key"] == k).unwrap();

    // 频道榜：按分数包含正常频道，排除高仿频道。
    let ch_items = find("channel")["snapshot"]["items"].as_array().unwrap();
    assert!(!ch_items.is_empty(), "channel snapshot empty: {body}");
    let ch_users: Vec<&str> = ch_items.iter().filter_map(|i| i["username"].as_str()).collect();
    assert!(ch_users.contains(&"web3_alpha_cn"), "{ch_users:?}");
    assert!(ch_users.contains(&"hd_cinema_archive"), "{ch_users:?}");
    assert!(!ch_users.contains(&"web3_alpha_vip888"), "impersonator leaked: {ch_users:?}");
    assert!(ch_items[0]["score"].as_f64().unwrap() > 0.0);
    assert!(ch_items[0]["grade"].is_string());
    assert!(ch_items[0]["activity_at"].is_string(), "channel snapshot should carry activity_at: {ch_items:?}");

    // 群组榜：活跃群达标并带评级。
    let gr_items = find("group")["snapshot"]["items"].as_array().unwrap();
    assert!(gr_items.iter().any(|i| i["username"] == "rust_zh_group"), "{body}");

    // 视频榜：完整长片入榜，38 秒诱饵短片被剔除。
    let vd_items = find("video")["snapshot"]["items"].as_array().unwrap();
    let vd_top = vd_items.iter().find(|i| i["doc_id"] == "msg:2001:888").expect("video snapshot item");
    assert!(vd_top["published_at"].is_string(), "video snapshot should carry published_at: {vd_top:?}");
    assert!(!vd_items.iter().any(|i| i["doc_id"] == "msg:2002:44"), "bait clip leaked: {vd_items:?}");

    // 新秀榜：有首次收录时间且在窗口内的频道/群组。
    let nw_items = find("newcomer")["snapshot"]["items"].as_array().unwrap();
    assert!(!nw_items.is_empty(), "newcomer snapshot empty: {body}");

    // 后台频道榜单：算法条目已落库，指标列带真实分数与评级。
    let (status, board) = h.admin("GET", "/api/admin/ranking-entries?key=channel", None).await;
    assert_eq!(status, 200, "{board}");
    let entries = board["entries"].as_array().unwrap();
    assert!(!entries.is_empty(), "{board}");
    assert!(entries.iter().all(|e| e["hidden"] == false));
    assert!(entries.iter().any(|e| e["meta"]["source"] == "algorithm"), "{board}");
    assert!(entries.iter().any(|e| e["metric"]["value"].as_f64().unwrap_or(0.0) > 0.0), "{board}");

    // 视频榜单：算法条目 target 为 doc_id，来源频道/群组可解析。
    let (status, vboard) = h.admin("GET", "/api/admin/ranking-entries?key=video", None).await;
    assert_eq!(status, 200, "{vboard}");
    let ventries = vboard["entries"].as_array().unwrap();
    assert!(ventries.iter().any(|e| e["target"] == "msg:2001:888" && e["source_peer"]["username"] == "hd_cinema_archive"), "{vboard}");

    // 下架（软删除）后：后台列表与公开榜单都不再出现，重算也不会复活。
    let first_id = entries[0]["id"].as_i64().unwrap();
    let first_target = entries[0]["target"].as_str().unwrap().to_string();
    let (status, _) = h
        .admin("DELETE", &format!("/api/admin/ranking-entries/{first_id}"), None)
        .await;
    assert_eq!(status, 200);
    let (_, board) = h.admin("GET", "/api/admin/ranking-entries?key=channel", None).await;
    assert!(board["entries"].as_array().unwrap().iter().all(|e| e["id"] != first_id), "{board}");
    let (_, body) = h.call("GET", "/api/rankings", None, None).await;
    let ch = body["rankings"].as_array().unwrap().iter().find(|r| r["def"]["key"] == "channel").unwrap();
    assert!(ch["entries"].as_array().unwrap().iter().all(|e| e["id"] != first_id), "{body}");

    let (status, body) = h.admin("POST", "/api/admin/rankings/recompute", None).await;
    assert_eq!(status, 200, "{body}");
    let (_, board) = h.admin("GET", "/api/admin/ranking-entries?key=channel", None).await;
    assert!(board["entries"].as_array().unwrap().iter().all(|e| e["id"] != first_id), "{board}");
    let (_, body) = h.call("GET", "/api/rankings", None, None).await;
    let ch = body["rankings"].as_array().unwrap().iter().find(|r| r["def"]["key"] == "channel").unwrap();
    let items = ch["snapshot"]["items"].as_array().unwrap();
    assert!(items.iter().all(|i| i["username"].as_str() != Some(first_target.trim_start_matches('@'))), "dismissed item resurrected: {items:?}");
}

#[tokio::test]
async fn admission_review_http_roundtrip_uses_new_status_and_tier() {
    let h = Harness::start().await;
    h.storage.upsert_admission_review(&AdmissionReview {
        chat_id: -1009001,
        chat_username: Some("admit_chan".into()),
        chat_title: "审核通道测试".into(),
        kind: "channel".into(),
        origin: "user_submit".into(),
        submitted_by: 9001,
        member_count: 800,
        bot_admin: true,
        flow_status: "pending_review".into(),
        ..Default::default()
    }).await.unwrap();
    let (status, body) = h.admin("GET", "/api/admin/admission-reviews?status=pending_review", None).await;
    assert_eq!(status, 200, "{body}");
    let rows = body["reviews"].as_array().unwrap();
    let row = rows.iter().find(|r| r["chat_id"] == -1009001).expect("admission row");
    assert_eq!(row["lifecycle_status"], "pending_review");
    let id = row["id"].as_i64().unwrap();
    let (status, body) = h.admin("POST", &format!("/api/admin/admission-reviews/{id}/review"), Some(json!({ "approve": true, "corrected_kind": "group", "human_result": { "reason": "人工确认" } }))).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["review"]["flow_status"], "approved");
    assert_eq!(body["review"]["tier"], "", "F 只在全量/群档案采集完成后写入");
    assert_eq!(body["review"]["kind"], "group");
    // 人工通过只代表进入 full 采集；任务按租约队列等待执行。
    let (_, task) = h
        .storage
        .claim_crawl_task_for_node("test-node", 300)
        .await
        .unwrap()
        .expect("full crawl task queued");
    assert_eq!(task.target, "@admit_chan");
    assert_eq!(task.stage, "full");
}

#[tokio::test]
async fn admission_review_exposes_rule_gate_and_sample_posts() {
    let h = Harness::start().await;
    h.storage
        .upsert_admission_review(&AdmissionReview {
            chat_id: -1009002,
            chat_username: Some("gate_chan".into()),
            chat_title: "规则门禁测试".into(),
            kind: "channel".into(),
            origin: "user_submit".into(),
            submitted_by: 9002,
            member_count: 1200,
            bot_admin: true,
            flow_status: "pending_review".into(),
            snapshot: json!({
                "about": "每日更新热门资源",
                "sample_posts": [
                    { "body": "样本帖 1", "views": 100 },
                    { "body": "样本帖 2", "views": 50 }
                ],
                "rule_gate": { "verdict": "reject", "reason_code": "gambling", "note": "casino promotion", "checks": [ { "key": "gambling", "label": "网赌推广", "value": "6 分 · 2/2 帖", "threshold": "≥3 分 或 ≥半数帖", "hit": true } ] }
            }),
            ..Default::default()
        })
        .await
        .unwrap();
    let (status, body) = h.admin("GET", "/api/admin/admission-reviews?status=pending_review", None).await;
    assert_eq!(status, 200, "{body}");
    let rows = body["reviews"].as_array().unwrap();
    let row = rows.iter().find(|r| r["chat_id"] == -1009002).expect("admission row");
    assert_eq!(row["rule_gate"]["verdict"], "reject");
    assert_eq!(row["rule_gate"]["checks"][0]["key"], "gambling");
    assert_eq!(row["rule_gate"]["checks"][0]["hit"], true);
    assert_eq!(row["rule_gate"]["reason_code"], "gambling");
    assert_eq!(row["snapshot"]["sample_posts"].as_array().unwrap().len(), 2);
    assert_eq!(row["about"], "每日更新热门资源");
}
#[tokio::test]
async fn tier_lifecycle_f_graduates_to_e_after_window() {
    let h = Harness::start().await;

    // 新建一个 F 档（全量收录·新秀期）群组，起始时间设为 31 天前。
    let old_f = chrono::Utc::now() - chrono::Duration::days(31);
    let f_group = TgPeer {
        id: 8801,
        username: Some("tier_f_group".into()),
        invite_hash: None,
        peer_type: "group".into(),
        title: "F档新秀期测试群".into(),
        about: "tier 生命周期测试".into(),
        member_count: 12_000,
        online_count: 800,
        avg_views: 1_500.0,
        active_posters_ratio: 0.12,
        tgcred_score: 0.55,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw: false,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: "F".into(),
        tier_since: Some(old_f),
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: Some(chrono::Utc::now()),
        updated_at: chrono::Utc::now(),
    };
    h.engine.ingest_peer(f_group).await.unwrap();

    let (status, body) = h.admin("POST", "/api/admin/rankings/recompute", None).await;
    assert_eq!(status, 200, "{body}");
    let p = h.storage.get_peer(8801).await.unwrap().unwrap();
    assert_eq!(p.tier, "E");
}

#[tokio::test]
async fn unified_ad_slots_and_order_lifecycle_http() {
    let h = Harness::start().await;
    let owner = 5010;
    let beneficiary = 5011;
    let chat_id = -1005010;

    h.storage
        .upsert_group_settings(&GroupSettings {
            chat_id,
            chat_title: "HTTP 广告分成频道".into(),
            owner_tg_uid: beneficiary,
            trigger_mode: "prefix".into(),
            auto_delete_secs: 60,
            allow_public_index: false,
            safe_mode: false,
            ..Default::default()
        })
        .await
        .unwrap();

    let (status, created) = h
        .admin(
            "POST",
            "/api/admin/ad-slots",
            Some(json!({
                "id": 0,
                "slot_key": "http_test_channel_ad",
                "name": "HTTP 测试频道广告",
                "kind": "channel_ad",
                "description": "integration",
                "price_cents": 1000,
                "duration_days": 7,
                "capacity": 2,
                "target_chat": chat_id.to_string(),
                "revenue_share_bps": 2500,
                "enabled": true
            })),
        )
        .await;
    assert_eq!(status, 200, "{created}");
    let slot_id = created["slot"]["id"].as_i64().unwrap();

    let (status, options) = h.admin("GET", "/api/admin/ad-options", None).await;
    assert_eq!(status, 200);
    assert_eq!(options["kinds"].as_array().unwrap().len(), 6);
    assert_eq!(options["statuses"].as_array().unwrap().len(), 8);
    assert_eq!(options["kinds"][0]["value"], "keyword_rank");
    assert_eq!(options["kinds"][4]["external"], true);

    let (status, slots) = h.admin("GET", "/api/admin/ad-slots", None).await;
    assert_eq!(status, 200);
    assert!(slots["slots"].as_array().unwrap().iter().any(|s| s["id"] == slot_id));

    let (status, body) = h
        .admin(
            "POST",
            &format!("/api/admin/wallets/{owner}/adjust"),
            Some(json!({"balance": "ad", "amount_cents": 2000, "memo": "ad test funding", "request_id": "ad-http-1"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let draft = AdOrderDraft {
        slot_id,
        request_key: "http-order-1".into(),
        title: "HTTP 广告订单".into(),
        target_url: "https://t.me/example".into(),
        content: "HTTP test".into(),
        ..Default::default()
    };
    let order = h.storage.create_ad_order(owner, &draft).await.unwrap();
    assert_eq!(order.status, AD_ORDER_PENDING_PAYMENT);
    let order = h.storage.pay_ad_order(order.id, owner).await.unwrap();

    let (status, list) = h
        .admin(
            "GET",
            "/api/admin/ad-orders?status=pending_review&kind=channel_ad&q=HTTP",
            None,
        )
        .await;
    assert_eq!(status, 200);
    assert!(list.as_array().unwrap().iter().any(|o| o["id"] == order.id), "{list}");

    let (status, reviewed) = h
        .admin(
            "POST",
            &format!("/api/admin/ad-orders/{}/review", order.id),
            Some(json!({"approve": true, "note": ""})),
        )
        .await;
    assert_eq!(status, 200, "{reviewed}");
    assert_eq!(reviewed["status"], "dispatching");

    let (status, delivered) = h
        .admin(
            "POST",
            &format!("/api/admin/ad-orders/{}/deliver", order.id),
            Some(json!({"message_id": 321})),
        )
        .await;
    assert_eq!(status, 200, "{delivered}");
    assert_eq!(delivered["status"], "active");
    assert_eq!(delivered["delivery_message_id"], 321);

    let (status, blocked_refund) = h
        .admin(
            "POST",
            &format!("/api/admin/ad-orders/{}/refund", order.id),
            Some(json!({"note": "too late"})),
        )
        .await;
    assert_eq!(status, 409, "{blocked_refund}");

    let (status, settle) = h
        .admin("POST", "/api/admin/earnings/settle", Some(json!({})))
        .await;
    assert_eq!(status, 200, "{settle}");
    assert_eq!(settle["ad_revenue_orders"], 1);
    assert_eq!(settle["ad_revenue_cents"], 250);
    assert_eq!(
        h.storage.get_wallet(beneficiary).await.unwrap().earning_balance_cents,
        250
    );

    let second = h
        .storage
        .create_ad_order(
            owner,
            &AdOrderDraft {
                request_key: "http-order-2".into(),
                ..draft
            },
        )
        .await
        .unwrap();
    let second = h.storage.pay_ad_order(second.id, owner).await.unwrap();
    let (status, rejected) = h
        .admin(
            "POST",
            &format!("/api/admin/ad-orders/{}/review", second.id),
            Some(json!({"approve": false, "note": "素材不符"})),
        )
        .await;
    assert_eq!(status, 200, "{rejected}");
    assert_eq!(rejected["status"], "rejected");
    assert_eq!(h.storage.get_wallet(owner).await.unwrap().ad_balance_cents, 1000);

    let (status, conflict) = h
        .admin("DELETE", &format!("/api/admin/ad-slots/{slot_id}"), None)
        .await;
    assert_eq!(status, 409, "{conflict}");
}


#[tokio::test]
async fn keyword_rank_click_redirect_records_event_and_never_open_redirects() {
    let h = Harness::start().await;
    let owner = 55_001i64;
    let mut slot = h
        .storage
        .list_ad_slots(true)
        .await
        .unwrap()
        .into_iter()
        .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
        .unwrap();
    slot.enabled = true;
    slot.rank_prices_cents = (1..=10).map(|n| n * 1_000).collect();
    let slot = h.storage.upsert_ad_slot(&slot).await.unwrap();
    h.storage
        .credit_ad_wallet(owner, 10_000, "dep:kwclick", "test")
        .await
        .unwrap();
    let order = h
        .storage
        .create_ad_order(
            owner,
            &AdOrderDraft {
                slot_id: slot.id,
                request_key: "kwclick:1".into(),
                title: "点击测试".into(),
                target_url: "https://t.me/click_target".into(),
                keyword: "Click Keyword".into(),
                rank_position: Some(1),
                quoted_price_cents: Some(1_000),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let paid = h.storage.pay_ad_order(order.id, owner).await.unwrap();
    let active = h
        .storage
        .review_ad_order(paid.id, true, "ok")
        .await
        .unwrap()
        .unwrap();

    let mut token = TrafficToken::new(
        TrafficPurpose::AdClick,
        owner,
        0,
        "",
        EntryKind::BotPrivate,
    );
    token.token = "tkwclicktest".to_string();
    token.order_id = Some(active.id);
    token.target_kind = "ad_order".to_string();
    token.target_ref = active.id.to_string();
    token.target_url = active.target_url.clone();
    token.meta = serde_json::json!({
        "placement": AD_KIND_KEYWORD_RANK,
        "keyword_norm": normalize_keyword("Click Keyword"),
        "query_norm": normalize_keyword("Click Keyword"),
        "rank": 1,
    });
    h.storage
        .create_traffic_tokens(&[token.clone()])
        .await
        .unwrap();

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let resp = client
        .get(format!("{}/r/{}", h.base, token.token))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 302);
    assert_eq!(
        resp.headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some("https://t.me/click_target")
    );

    let snapshot = h
        .storage
        .keyword_traffic_snapshot(
            "Click Keyword",
            AD_KEYWORD_RANK_COUNT,
            chrono::Utc::now() + chrono::Duration::days(1),
        )
        .await
        .unwrap();
    assert_eq!(snapshot.ad_clicks_yesterday, 1);

    let missing = client
        .get(format!("{}/r/t_missing_link", h.base))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status().as_u16(), 404);

    // HTTP 跳转无法证明真实点击者：bot_private 令牌只按 token_bound 归属；无 target 的令牌不可跳转。
    let events = h
        .storage
        .list_traffic_events(None, Some(active.id), 20)
        .await
        .unwrap();
    assert!(events.iter().any(|e| {
        e.event_type == TRAFFIC_EVENT_AD_CLICK
            && e.attribution_level == AttributionLevel::TokenBound.as_str()
            && e.tg_user_id == Some(owner)
    }));
}

#[tokio::test]
async fn admin_index_switch_is_not_locked_for_gate_hidden_harmful_content() {
    let h = Harness::start().await;
    let doc_id = "msg:2001:990001";
    let doc = IndexedDocument {
        doc_id: doc_id.into(),
        doc_kind: DocKind::Post,
        peer_id: 2001,
        peer_username: Some("hd_cinema_archive".into()),
        peer_title: "高清影视".into(),
        message_id: Some(990001),
        url: "https://t.me/hd_cinema_archive/990001".into(),
        title: "内容样本".into(),
        body: "澳门娱乐城 百家乐 真人视讯 首存送彩金 返水".into(),
        media_codes: vec![],
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: String::new(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: chrono::Utc::now(),
        indexed_at: chrono::Utc::now(),
    };
    h.engine.ingest_document(doc).await.unwrap();
    let stored = h.storage.get_document(doc_id).await.unwrap().expect("gate row kept");
    assert_eq!((stored.status.as_str(), stored.gate_reason.as_str()), ("hidden", "gambling"));

    // 后台是数据面：索引开关可人工打开（安全/有害内容也不锁死）。
    let (status, body) = h
        .admin("POST", "/api/admin/peers/2001/quick", Some(json!({"doc_id": doc_id, "doc_status": "indexed"})))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(h.storage.get_document(doc_id).await.unwrap().unwrap().status, "indexed");
    let search = || async {
        h.engine
            .search(SearchRequest { raw_query: "百家乐".into(), bot_profile: BotProfileMode::FullAccess, ..Default::default() })
            .await
            .unwrap()
    };
    assert!(search().await.hits.iter().any(|hit| hit.document.doc_id == doc_id), "enabled row is searchable");

    let (status, body) = h
        .admin("POST", "/api/admin/peers/2001/quick", Some(json!({"doc_id": doc_id, "doc_status": "hidden"})))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(h.storage.get_document(doc_id).await.unwrap().unwrap().status, "hidden");
    assert!(search().await.hits.iter().all(|hit| hit.document.doc_id != doc_id), "disabled row is unsearchable");
}

#[tokio::test]
async fn peer_index_switch_does_not_overwrite_single_document_status() {
    let h = Harness::start().await;
    let peer_id = -2002;
    h.engine
        .ingest_peer(TgPeer {
            id: peer_id,
            username: Some("visible_peer".into()),
            invite_hash: None,
            peer_type: "channel".into(),
            title: "主体开关测试".into(),
            about: "正常频道".into(),
            member_count: 500,
            online_count: 0,
            avg_views: 10.0,
            active_posters_ratio: 0.0,
            tgcred_score: 0.3,
            quality_score: 0.5,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: PEER_STATUS_INDEXED.into(),
            tier: "G".into(),
            tier_since: Some(chrono::Utc::now()),
            resident_account_id: None,
            last_crawled_msg_id: 0,
            last_message_at: None,
            updated_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
    let mk = |doc_id: &str, msg: i64, body: &str| IndexedDocument {
        doc_id: doc_id.into(),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: Some("visible_peer".into()),
        peer_title: "主体开关测试".into(),
        message_id: Some(msg),
        url: format!("https://t.me/visible_peer/{msg}"),
        title: body.chars().take(20).collect(),
        body: body.into(),
        media_codes: vec![],
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: "G".into(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: chrono::Utc::now(),
        indexed_at: chrono::Utc::now(),
    };
    h.engine
        .ingest_document(mk("msg:-2002:1", 1, "正常资源 每日更新 高清合集"))
        .await
        .unwrap();
    h.engine
        .ingest_document(mk("msg:-2002:2", 2, "澳门娱乐城 百家乐 真人视讯 首存送彩金 返水"))
        .await
        .unwrap();
    assert_eq!(h.storage.get_document("msg:-2002:1").await.unwrap().unwrap().status, "indexed");
    assert_eq!(h.storage.get_document("msg:-2002:2").await.unwrap().unwrap().status, "hidden");
    // D04：DocProcessor 阶段指标记录事实抽取 / 门禁 / 标注 / 索引决策。
    let pm = h.storage.get_metrics().await.unwrap().ingest.processor;
    assert!(pm.docs_processed >= 2, "{pm:?}");
    assert!(pm.annotations_produced > 0, "{pm:?}");
    assert!(pm.hidden_gate >= 1, "{pm:?}");
    assert!(pm.lexical_docs + pm.hybrid_docs >= 1, "{pm:?}");
    assert!(pm.process_ms_max <= pm.process_ms_sum, "{pm:?}");

    // 隐藏主体：只关闭主体，不改写单条文档状态。
    let (status, body) = h
        .admin("POST", &format!("/api/admin/peers/{peer_id}/quick"), Some(json!({"status": "hidden"})))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(h.storage.get_peer(peer_id).await.unwrap().unwrap().status, "hidden");
    assert_eq!(h.storage.get_document("msg:-2002:1").await.unwrap().unwrap().status, "indexed");
    assert_eq!(h.storage.get_document("msg:-2002:2").await.unwrap().unwrap().status, "hidden");

    // 重新索引主体：只恢复原本单条为 indexed 的文档，逐条隐藏保持隐藏。
    let (status, body) = h
        .admin("POST", &format!("/api/admin/peers/{peer_id}/quick"), Some(json!({"status": "indexed"})))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(h.storage.get_peer(peer_id).await.unwrap().unwrap().status, "indexed");
    assert_eq!(h.storage.get_document("msg:-2002:1").await.unwrap().unwrap().status, "indexed");
    assert_eq!(h.storage.get_document("msg:-2002:2").await.unwrap().unwrap().status, "hidden");

    let hits = h
        .engine
        .search(SearchRequest { raw_query: "正常资源".into(), ..Default::default() })
        .await
        .unwrap();
    assert!(hits.hits.iter().any(|hit| hit.document.doc_id == "msg:-2002:1"));
    let hidden_hits = h
        .engine
        .search(SearchRequest { raw_query: "百家乐".into(), ..Default::default() })
        .await
        .unwrap();
    assert!(hidden_hits.hits.iter().all(|hit| hit.document.doc_id != "msg:-2002:2"));
}

fn signed_init_data(token: &str, uid: i64, username: &str, auth_date: i64) -> String {
    use sousou_admin::webapp_auth::hmac_sha256;
    let user = json!({ "id": uid, "username": username, "first_name": "测试" }).to_string();
    let mut fields = vec![
        ("auth_date".to_string(), auth_date.to_string()),
        ("query_id".to_string(), "AAHdF6IQAAAAAN0XohDhrOrc".to_string()),
        ("user".to_string(), user.clone()),
    ];
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    let check_string = fields
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n");
    let secret = hmac_sha256(b"WebAppData", token.as_bytes());
    let hash = hmac_sha256(&secret, check_string.as_bytes());
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "auth_date={}&query_id={}&user={}&hash={}",
        auth_date,
        "AAHdF6IQAAAAAN0XohDhrOrc",
        url::form_urlencoded::byte_serialize(user.as_bytes()).collect::<String>(),
        hex
    )
}

async fn call_with_init_data(
    base: &str,
    method: &str,
    path: &str,
    init_data: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let client = reqwest::Client::new();
    let url = format!("{base}{path}");
    let mut req = match method {
        "GET" => client.get(&url),
        "PUT" => client.put(&url),
        _ => unreachable!(),
    };
    req = req.header("x-telegram-init-data", init_data);
    if let Some(b) = body {
        req = req.json(&b);
    }
    let resp = req.send().await.unwrap();
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

#[tokio::test]
async fn webapp_preferences_require_init_data_and_roundtrip() {
    let _ = sousou_bootstrap::ensure_tls_provider();
    let token = "123456:TEST-bot-token";
    let mut config = AppConfig::from_env();
    config.bot_endpoints = vec![BotEndpointConfig {
        token: token.to_string(),
        username: "sousou_test_bot".to_string(),
        profile_mode: BotProfileMode::FullAccess,
        companion_bot_username: None,
    }];
    config.database_url = None;
    config.admin_api_token = TOKEN.into();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let app = build_admin_router(AdminState { config, engine: engine.clone(), crawler, payment: None });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let base = format!("http://{addr}");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    // 无/伪造 initData 一律 401：偏好与画像接口不信任页面自报 uid。
    let (status, _) = call_with_init_data(&base, "GET", "/api/webapp/preferences", "auth_date=1&user=%7B%7D&hash=00", None).await;
    assert_eq!(status, 401);
    let (status, _) = call_with_init_data(&base, "GET", "/api/webapp/behavior", "", None).await;
    assert_eq!(status, 401);

    let init = signed_init_data(token, 8801, "pref_user", now);
    let (status, body) = call_with_init_data(&base, "GET", "/api/webapp/preferences", &init, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["preference"]["city"], "");
    assert_eq!(body["preference"]["notifications_enabled"], true);

    let (status, body) = call_with_init_data(
        &base,
        "PUT",
        "/api/webapp/preferences",
        &init,
        Some(json!({
            "city": " 杭州 ",
            "domains": ["AI", "ai", "影视"],
            "content_types": ["Video", "video"],
            "languages": ["ZH", "en"],
            "digest_subscribed": true,
            "notifications_enabled": false
        })),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["preference"]["city"], "杭州");
    assert_eq!(body["preference"]["domains"], json!(["ai", "影视"]));
    assert_eq!(body["preference"]["content_types"], json!(["video"]));
    assert_eq!(body["preference"]["digest_subscribed"], true);
    assert_eq!(body["preference"]["notifications_enabled"], false);

    let (status, body) = call_with_init_data(&base, "GET", "/api/webapp/behavior", &init, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["preference"]["city"], "杭州");
    assert_eq!(body["preference"]["notifications_enabled"], false);
    assert_eq!(body["profile"]["tg_user_id"], 8801);
    assert_eq!(body["profile"]["adult_affinity"], 0.5);

    let (status, body) = call_with_init_data(&base, "PUT", "/api/webapp/preferences", &init, Some(json!({"clear": true}))).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["cleared"], true);
    let (_, body) = call_with_init_data(&base, "GET", "/api/webapp/preferences", &init, None).await;
    assert_eq!(body["preference"]["city"], "");
    assert_eq!(body["preference"]["digest_subscribed"], false);
    assert_eq!(body["preference"]["notifications_enabled"], true);
}

#[tokio::test]
async fn discover_categories_personalizes_only_with_verified_init_data() {
    let _ = sousou_bootstrap::ensure_tls_provider();
    let token = "123456:TEST-bot-token";
    let mut config = AppConfig::from_env();
    config.bot_endpoints = vec![BotEndpointConfig {
        token: token.to_string(),
        username: "sousou_test_bot".to_string(),
        profile_mode: BotProfileMode::FullAccess,
        companion_bot_username: None,
    }];
    config.database_url = None;
    config.admin_api_token = TOKEN.into();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let app = build_admin_router(AdminState { config, engine: engine.clone(), crawler, payment: None });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let base = format!("http://{addr}");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    // 匿名：不个性化，只按搜索次数降序。
    let client = reqwest::Client::new();
    let resp = client.get(format!("{base}/api/discover/categories")).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = serde_json::from_str(&resp.text().await.unwrap()).unwrap();
    assert_eq!(body["personalized"], false);
    assert_eq!(body["degraded"], false);
    assert_eq!(body["pipeline"]["degradation"]["degraded"], false);

    // 伪造 initData 与匿名等价：不信任页面自报身份。
    let resp = client
        .get(format!("{base}/api/discover/categories"))
        .header("x-telegram-init-data", "auth_date=1&user=%7B%7D&hash=00")
        .send()
        .await
        .unwrap();
    let body: Value = serde_json::from_str(&resp.text().await.unwrap()).unwrap();
    assert_eq!(body["personalized"], false);

    // 验签通过：个性化开启。
    let init = signed_init_data(token, 8802, "disc_user", now);
    let resp = client
        .get(format!("{base}/api/discover/categories"))
        .header("x-telegram-init-data", &init)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = serde_json::from_str(&resp.text().await.unwrap()).unwrap();
    assert_eq!(body["personalized"], true);
}

#[tokio::test]
async fn cloned_bots_split_and_growth_endpoint() {
    let h = Harness::start().await;
    let now = chrono::Utc::now();
    // 一个用户克隆 BOT（owner = 8801）+ 一个系统级 DB BOT（owner 为空）
    for (username, owner, name) in [
        ("clone_one_bot", Some(8801_i64), "克隆一号"),
        ("system_two_bot", None, "系统二号"),
    ] {
        h.storage
            .upsert_bot_instance(&BotInstance {
                bot_username: username.into(),
                bot_id: None,
                owner_tg_uid: owner,
                bot_name: name.into(),
                token_cipher: "v1:abc".into(),
                token_masked: "123456:***".into(),
                profile_mode: BotProfileMode::FullAccess,
                companion_bot_username: None,
                parent_bot_username: None,
                is_active: true,
                profile_aligned: true,
                profile_drift: vec![],
                revenue_enabled: true,
                last_profile_check_at: None,
                last_seen_at: None,
                total_queries: 0,
                created_at: now,
                updated_at: now,
            })
            .await
            .unwrap();
    }
    h.storage
        .create_search_task(&SearchTask {
            query_token: "clone-growth-token".into(),
            bot_username: "clone_one_bot".into(),
            chat_id: 8801,
            tg_user_id: Some(8801),
            keyword: "量子计算".into(),
            status: "done".into(),
            created_at: Some(now),
            ..Default::default()
        })
        .await
        .unwrap();
    h.storage
        .record_traffic_events(&[TrafficEvent {
            event_type: TRAFFIC_EVENT_IMPRESSION.to_string(),
            occurred_at: Some(now),
            received_at: Some(now),
            tg_user_id: Some(8801),
            bot_username: "clone_one_bot".into(),
            ..Default::default()
        }])
        .await
        .unwrap();

    // 系统 BOT 分页（tab=system）只含系统级；克隆 BOT 分页（tab=clone）只含用户克隆。
    let (status, body) = h.admin("GET", "/api/admin/bot-instances?tab=system", None).await;
    assert_eq!(status, 200, "{body}");
    let sys: Vec<&Value> = body["instances"].as_array().unwrap().iter().filter(|r| r["kind"] == "system").collect();
    assert!(sys.iter().all(|r| r["kind"] == "system"));
    assert!(body["instances"].as_array().unwrap().iter().any(|r| r["bot_username"] == "system_two_bot"));

    let (status, body) = h.admin("GET", "/api/admin/bot-instances?tab=clone", None).await;
    assert_eq!(status, 200, "{body}");
    let clones = body["instances"].as_array().unwrap();
    assert!(clones.iter().all(|r| r["kind"] == "user"));
    let mine = clones.iter().find(|r| r["bot_username"] == "clone_one_bot").expect("clone_one_bot listed");
    assert_eq!(mine["kind"], "user");

    // 克隆 BOT 专属分页：来源（owner）/渠道/类型/人数/功能状态
    let (status, body) = h.admin("GET", "/api/admin/cloned-bots?source=8801", None).await;
    assert_eq!(status, 200, "{body}");
    let rows = body["instances"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["bot_username"], "clone_one_bot");
    assert_eq!(row["source_uid"], 8801);
    assert_eq!(row["active_users"], 1);
    assert_eq!(row["is_active"], true);
    assert_eq!(row["profile_aligned"], true);
    assert_eq!(row["revenue_enabled"], true);
    assert_eq!(row["profile_mode"], "full_access");

    // 每日增长抽屉：7 天按渠道归因（搜索任务 1、曝光 1）
    let (status, body) = h
        .admin("GET", "/api/admin/bot-instances/clone_one_bot/growth?days=7", None)
        .await;
    assert_eq!(status, 200, "{body}");
    let daily = body["daily"].as_array().unwrap();
    assert_eq!(daily.len(), 7);
    let today = daily.last().unwrap();
    assert_eq!(today["search_tasks"], 1);
    assert_eq!(today["active_users"], 1);
    assert_eq!(today["impressions"], 1);

    // 未知 BOT 404
    let (status, _) = h.admin("GET", "/api/admin/bot-instances/no_such_bot/growth", None).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn daily_digest_goes_through_notify_jobs_and_respects_subscription() {
    let h = Harness::start().await;
    // 固定在 2026-12-22 10:00 北京时间：避开 23:00–09:00 静默窗，测试不随运行时钟漂移。
    let now = chrono::TimeZone::with_ymd_and_hms(&chrono::Utc, 2026, 12, 22, 2, 0, 0).unwrap();
    // 种子数据：一个热词（落在日报 24h 窗口内）+ 两条榜单推荐，供日报生成可点击按钮。
    h.storage.record_search_log_at(
        Some(8801),
        "sousou_test_bot",
        "rust 日报热词",
        1,
        10,
        now - chrono::Duration::hours(1),
    );
    h.storage
        .save_ranking_snapshot(
            "channel",
            &json!([
                {
                    "title": "Rust 日报频道",
                    "username": "rust_daily_chan",
                    "peer_id": -9901,
                    "peer_type": "channel",
                    "member_count": 1234,
                    "tier": "E"
                },
                {
                    "title": "Rust 日报群",
                    "username": "rust_daily_group",
                    "peer_id": -9902,
                    "peer_type": "group",
                    "member_count": 567,
                    "tier": "F"
                }
            ]),
        )
        .await
        .unwrap();
    // 8801 订阅日报，8802 未订阅
    h.storage
        .upsert_user_preference(&UserPreference {
            tg_user_id: 8801,
            digest_subscribed: true,
            ..Default::default()
        })
        .await
        .unwrap();
    h.storage
        .upsert_user_preference(&UserPreference {
            tg_user_id: 8802,
            digest_subscribed: false,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(h.storage.list_digest_subscribers().await.unwrap(), vec![8801]);

    let (queued, total) =
        sousou_core::digest::enqueue_daily_digests_now(h.storage.as_ref(), "sousou_test_bot", now).await;
    assert_eq!((queued, total), (1, 1), "only subscribed users get a digest job");

    // 投递走统一 bot_jobs(job_kind=notify, template=daily_digest)，同一天幂等
    let jobs = h
        .storage
        .claim_due_bot_jobs("sousou_test_bot", "test-owner", 10, 60)
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].job_kind, "notify");
    assert_eq!(jobs[0].chat_id, 8801);
    assert_eq!(jobs[0].payload["template"], "daily_digest");
    for var in ["日期", "热词", "新上榜", "推荐"] {
        assert!(jobs[0].payload["vars"].get(var).is_some(), "missing digest var {var}");
    }
    let buttons = jobs[0].payload["buttons"]
        .as_array()
        .expect("daily digest must carry tracked inline buttons");
    assert!(buttons.len() >= 2, "hot keyword + recommended entity buttons: {buttons:?}");
    let mut purposes = std::collections::HashSet::new();
    for row in buttons {
        for cell in row.as_array().into_iter().flatten() {
            let pair = cell.as_array().expect("button cell is [label, url]");
            let label = pair[0].as_str().unwrap();
            let url = pair[1].as_str().unwrap();
            assert!(!label.trim().is_empty());
            assert!(
                url.starts_with("https://t.me/sousou_test_bot?start=t"),
                "digest button must be a tracked bot deep link: {url}"
            );
            let token = url.split("start=").nth(1).unwrap();
            let row_token = h
                .storage
                .get_traffic_token(token)
                .await
                .unwrap()
                .expect("digest button token persisted");
            assert_eq!(
                row_token.meta.get("surface").and_then(|v| v.as_str()),
                Some("daily_digest")
            );
            purposes.insert(row_token.purpose.clone());
        }
    }
    assert!(purposes.contains("search_intent"), "hot keyword token purpose: {purposes:?}");
    assert!(purposes.contains("daily_digest"), "recommended entity token purpose: {purposes:?}");

    // 入队即记 served，且按用户+日幂等；后续点击由 /start 写 click。
    let events = h.storage.list_user_traffic_events(8801, None, 20).await.unwrap();
    assert!(
        events.iter().any(|e| {
            e.event_type == TRAFFIC_EVENT_SERVED
                && e.surface == "daily_digest"
                && e.target_ref == sousou_core::digest::digest_day_label(now)
        }),
        "daily digest served event missing: {events:?}"
    );
    // 模板注册表里存在 daily_digest 且默认文案变量合法
    let spec = sousou_bot::notify::spec("daily_digest").expect("daily_digest template registered");
    sousou_bot::notify::validate(spec.key, spec.default).unwrap();

    // 同一天再次触发：dedupe_key 幂等，不产生第二个任务（仍只有上面那一条）
    let (_, _) =
        sousou_core::digest::enqueue_daily_digests_now(h.storage.as_ref(), "sousou_test_bot", now).await;
    let jobs_after = h
        .storage
        .claim_due_bot_jobs("sousou_test_bot", "test-owner-2", 10, 60)
        .await
        .unwrap();
    assert!(jobs_after.is_empty(), "same day digest is idempotent");
}

#[tokio::test]
async fn discovery_feedback_requires_init_data_and_feeds_metrics() {
    let _ = sousou_bootstrap::ensure_tls_provider();
    let token = "123456:TEST-bot-token";
    let mut config = AppConfig::from_env();
    config.bot_endpoints = vec![BotEndpointConfig {
        token: token.to_string(),
        username: "sousou_test_bot".to_string(),
        profile_mode: BotProfileMode::FullAccess,
        companion_bot_username: None,
    }];
    config.database_url = None;
    config.admin_api_token = TOKEN.into();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let app = build_admin_router(AdminState { config, engine: engine.clone(), crawler, payment: None });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let base = format!("http://{addr}");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let client = reqwest::Client::new();

    // 无 initData：401，不写入任何反馈。
    let resp = client
        .post(format!("{base}/api/webapp/discovery/feedback"))
        .json(&json!({"peer_id": -51, "action": "not_interested"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 401);

    let init = signed_init_data(token, 8803, "fb_user", now);
    let resp = client
        .post(format!("{base}/api/webapp/discovery/feedback"))
        .header("x-telegram-init-data", &init)
        .json(&json!({"peer_id": -51, "action": "not_interested"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);

    // 反馈落入统一 traffic_events，并进入管理端发现页指标。
    let events = storage
        .list_user_traffic_events(8803, None, 10)
        .await
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, TRAFFIC_EVENT_NOT_INTERESTED);
    assert_eq!(events[0].target_ref, "-51");

    let (status, body) = h_admin_get(&base, "/api/admin/discovery/metrics?days=7").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["not_interested"], 1);
    assert_eq!(body["top_not_interested"][0][0], "-51");

    // 画像读取后，该主体被排除在发现页候选之外。
    let profile = sousou_core::load_discovery_profile(storage.as_ref(), 8803).await;
    assert_eq!(profile.negative_peer_ids, vec![-51]);
}

#[tokio::test]
async fn annotations_reannotate_human_override_and_taxonomy_guard() {
    let h = Harness::start().await;
    // 版本重打：扫描已入库内容 → 按当前规则版本写标注（幂等）
    let (status, body) = h
        .admin("POST", "/api/admin/annotations/reannotate", Some(json!({"limit": 50})))
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body["scanned"].as_u64().unwrap_or(0) >= 1, "{body}");
    let doc_id = body["sample_doc_id"].as_str().expect("sample doc id").to_string();

    let (status, body) = h
        .admin(
            "GET",
            &format!("/api/admin/annotations?subject_type=content&subject_id={doc_id}"),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let anns = body["annotations"].as_array().unwrap();
    assert!(
        anns.iter().any(|a| a["key"] == "content_cluster_id" && a["source"] == "rule"),
        "rule annotations should be listed: {body}"
    );

    // 人工修正：source=human 覆盖同 key（旧 rule active 置 superseded）
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/annotations",
            Some(json!({"subject_type":"content","subject_id":doc_id,"key":"adult","value":true})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let adult = body["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["key"] == "adult")
        .expect("adult annotation present");
    assert_eq!(adult["source"], "human", "{body}");
    assert_eq!(adult["value"], true, "{body}");

    // 版本重打不得覆盖人工 active（来源优先级守卫）
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/annotations/reannotate",
            Some(json!({"doc_id": doc_id})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = h
        .admin(
            "GET",
            &format!("/api/admin/annotations?subject_type=content&subject_id={doc_id}"),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let adult = body["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["key"] == "adult")
        .expect("adult annotation present after reannotate");
    assert_eq!(adult["source"], "human", "reannotate must not override human: {body}");
    assert_eq!(adult["value"], true, "{body}");

    // 硬红线 & 不可人工改 key 一律拒绝
    let (status, _) = h
        .admin(
            "POST",
            "/api/admin/annotations",
            Some(json!({"subject_type":"content","subject_id":doc_id,"key":"safety_redline","value":true})),
        )
        .await;
    assert_eq!(status, 400, "hard redline annotations must not be human-edited");
    let (status, _) = h
        .admin(
            "POST",
            "/api/admin/annotations",
            Some(json!({"subject_type":"content","subject_id":doc_id,"key":"doc_kind","value":"video"})),
        )
        .await;
    assert_eq!(status, 400, "non human-editable tags must be rejected");
}
#[tokio::test]
async fn backup_search_pipeline_is_degraded_lexical_only() {
    let h = Harness::start().await;
    let resp = h
        .engine
        .pipeline
        .execute_backup(SearchRequest {
            raw_query: "SSNI-888".into(),
            page_size: 5,
            ..Default::default()
        })
        .await
        .expect("backup pipeline should return basic lexical results");
    assert!(resp.degraded, "backup response must be marked degraded");
    assert_eq!(resp.degraded_reason.as_deref(), Some("backup:lexical_only"));
    assert!(!resp.hits.is_empty(), "seeded SSNI-888 docs should be found by the lexical backup path");
    assert!(resp.top_ad.is_none() && resp.ranked_ads.is_empty(), "backup path skips ads");
}
#[tokio::test]
async fn index_facets_endpoint_returns_fast_field_counts() {
    let h = Harness::start().await;
    let (status, body) = h.admin("GET", "/api/admin/index/facets?field=tier", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["field"], "tier");
    let counts = body["counts"].as_array().expect("facets response must contain counts");
    assert!(!counts.is_empty(), "seeded docs should expose tier fast-field counts: {body}");
    assert!(counts.iter().any(|row| row[0] == "F" && row[1].as_u64().unwrap_or(0) > 0), "{body}");

    let (status, body) = h.admin("GET", "/api/admin/index/facets?field=category", None).await;
    assert_eq!(status, 200, "{body}");
    let categories = body["counts"].as_array().expect("category facet counts");
    assert!(categories.iter().any(|row| row[0] == "content"), "{body}");

    let (status, _) = h.admin("GET", "/api/admin/index/facets?field=title", None).await;
    assert_eq!(status, 400, "unsupported facet field must be rejected");
    let (status, _) = h.call("GET", "/api/admin/index/facets?field=tier", None, None).await;
    assert_eq!(status, 401, "facet endpoint requires admin token");
}
#[tokio::test]
async fn adapter_health_admin_reset_and_public_metric_redaction() {
    let h = Harness::start().await;
    let key = "source:test_secret_adapter";
    let policy = AdapterHealthPolicy {
        failure_threshold: 2,
        cooldown_secs: 60,
        probe_lease_secs: 30,
    };
    let now = chrono::Utc::now();
    for _ in 0..2 {
        h.storage
            .finish_adapter_call(
                key,
                "node-internal-alpha",
                false,
                Some("https://internal.invalid token=secret-abc"),
                &policy,
                now,
            )
            .await
            .unwrap();
    }

    let (status, overview) = h.admin("GET", "/api/admin/overview", None).await;
    assert_eq!(status, 200, "{overview}");
    let rows = overview["metrics"]["adapter_health"].as_array().expect("admin adapter rows");
    let full = rows.iter().find(|r| r["adapter_key"] == key).expect("adapter row");
    assert_eq!(full["state"], "open");
    assert!(full["last_error"].as_str().unwrap().contains("secret-abc"));

    let (status, listed) = h.admin("GET", "/api/admin/adapter-health", None).await;
    assert_eq!(status, 200, "{listed}");
    assert!(listed["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["adapter_key"] == key));

    // 公开指标保留状态，但不泄漏原始错误、内部节点名或探针归属。
    let (status, public) = h.call("GET", "/api/metrics", None, None).await;
    assert_eq!(status, 200, "{public}");
    let public_row = public["adapter_health"]
        .as_array()
        .expect("public adapter rows")
        .iter()
        .find(|r| r["adapter_key"] == key)
        .expect("public adapter row");
    assert_eq!(public_row["state"], "open");
    assert_eq!(public_row["consecutive_failures"], 2);
    assert!(public_row.get("last_error").is_none());
    assert!(public_row.get("last_node").is_none());
    assert!(public_row.get("probe_owner").is_none());
    assert_eq!(public_row["last_error_present"], true);
    assert!(!public.to_string().contains("secret-abc"));

    assert_eq!(
        h.call("POST", "/api/admin/adapter-health/reset", Some(json!({"adapter_key": key})), None)
            .await
            .0,
        401
    );
    let (status, _) = h
        .admin(
            "POST",
            "/api/admin/adapter-health/reset",
            Some(json!({"adapter_key": "source:does_not_exist"})),
        )
        .await;
    assert_eq!(status, 404, "resetting an unknown key must not fabricate a row");

    let (status, reset) = h
        .admin(
            "POST",
            "/api/admin/adapter-health/reset",
            Some(json!({"adapter_key": key})),
        )
        .await;
    assert_eq!(status, 200, "{reset}");
    assert_eq!(reset["health"]["state"], "healthy");
    assert_eq!(reset["health"]["consecutive_failures"], 0);
    assert_eq!(reset["health"]["last_error"], "");

    let (status, listed) = h.admin("GET", "/api/admin/adapter-health", None).await;
    assert_eq!(status, 200, "{listed}");
    let healed = listed["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["adapter_key"] == key)
        .expect("healed adapter row");
    assert_eq!(healed["state"], "healthy");
    assert_eq!(healed["total_failures"], 2, "reset keeps historical totals");

    let (status, audit) = h.admin("GET", "/api/admin/audit?limit=50", None).await;
    assert_eq!(status, 200, "{audit}");
    assert!(audit.to_string().contains("adapter_health.reset"), "{audit}");
}

async fn h_admin_get(base: &str, path: &str) -> (u16, Value) {
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{base}{path}"))
        .header("x-admin-token", TOKEN)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

#[tokio::test]
async fn index_reconcile_endpoint_reports_drift_and_recovers() {
    let h = Harness::start().await;
    let peer_id = -5_150_505i64;
    let now = chrono::Utc::now();
    let doc = IndexedDocument {
        doc_id: "ri05:admin:1".into(),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: Some("ri05_admin".into()),
        peer_title: "RI05 Admin".into(),
        message_id: Some(1),
        url: "https://t.me/ri05_admin/1".into(),
        title: "RI05 reconcile admin fixture".into(),
        body: "normal searchable content long enough for lexical indexing".into(),
        media_codes: Vec::new(),
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: "F".into(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: now,
        indexed_at: now,
    };
    h.engine.ingest_document(doc.clone()).await.expect("ingest fixture");
    let path = format!("/api/admin/index/reconcile?peer_id={peer_id}");
    let (status, body) = h.admin("GET", &path, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["db_indexed_docs"], 1, "{body}");
    assert_eq!(body["index_indexed_docs"], 1, "{body}");
    assert_eq!(body["drift_peers"], 0, "{body}");
    assert_eq!(body["items"][0]["status"], "ok", "{body}");
    assert_eq!(body["items"][0]["index_latest_message_id"], 1);
    assert_eq!(
        h.call("GET", "/api/admin/index/reconcile", None, None).await.0,
        401
    );

    h.engine
        .lexical
        .remove_documents(&[doc.doc_id.clone()])
        .await
        .expect("index-only remove");
    let drift_path = format!("/api/admin/index/reconcile?peer_id={peer_id}&only_drift=true&limit=1");
    let (status, body) = h.admin("GET", &drift_path, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["drift_peers"], 1, "{body}");
    assert_eq!(body["items"].as_array().unwrap().len(), 1, "{body}");
    assert_eq!(body["items"][0]["status"], "missing_in_index", "{body}");
    assert_eq!(body["items"][0]["index_delta"], -1, "{body}");
    assert_eq!(body["returned"], 1);
    assert_eq!(body["truncated"], false);

    h.engine.rebuild_lexical_from_storage().await.expect("rebuild");
    let (status, body) = h.admin("GET", &path, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["drift_peers"], 0, "{body}");
    assert_eq!(body["items"][0]["status"], "ok", "{body}");
}

#[tokio::test]
async fn trends_endpoint_exposes_versioned_demand_and_supply_metrics() {
    let h = Harness::start().await;
    let now = chrono::Utc::now();
    let doc = IndexedDocument {
        doc_id: "ri06:admin:1".into(),
        doc_kind: DocKind::Post,
        peer_id: -6_060_606,
        peer_username: Some("ri06_trend".into()),
        peer_title: "RI06 Trend".into(),
        message_id: Some(1),
        url: "https://t.me/ri06_trend/1".into(),
        title: "中文字幕 高清 测试".into(),
        body: "normal supply trend fixture with chinese subtitles".into(),
        media_codes: Vec::new(),
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: "F".into(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: now,
        indexed_at: now,
    };
    h.engine.ingest_document(doc).await.expect("ingest trend fixture");
    h.storage
        .record_search_log(&SearchLogRecord { tg_user_id: None, source_group_id: None, bot_username: "ri06bot", query: "中文字幕 高清", category: "test", result_count: 2, latency_ms: 0, chat_type: "private" })
        .await
        .unwrap();
    h.storage
        .record_search_log(&SearchLogRecord { tg_user_id: None, source_group_id: None, bot_username: "ri06bot", query: "中文字幕", category: "test", result_count: 0, latency_ms: 0, chat_type: "private" })
        .await
        .unwrap();

    let (status, body) = h.admin("GET", "/api/admin/trends?window=7d&top=3", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["algorithm_version"], TREND_ALGORITHM_VERSION);
    assert_eq!(body["term_group_registry_version"], 1);
    assert_eq!(body["term_group_source"], "builtin_seed_v1");
    assert_eq!(body["window"]["code"], "7d");
    assert!(body["window"]["from"].is_string());
    assert!(body["window"]["to"].is_string());
    assert_eq!(body["demand"]["sources"][0], "search_logs");
    assert_eq!(body["supply"]["sources"][0], "indexed_documents");
    assert!(body["demand"]["total_searches"].as_u64().unwrap() >= 2, "{body}");
    assert!(body["supply"]["total_documents"].as_u64().unwrap() >= 1, "{body}");
    assert!(body["supply"]["total_publishers"].as_u64().unwrap() >= 1, "{body}");
    assert!(body["demand"]["rows"].as_array().unwrap().len() <= 3);

    let demand_rows = body["demand"]["rows"].as_array().unwrap();
    assert!(demand_rows.iter().any(|row| row["group_id"] == "subtitle_zh"), "{body}");
    for row in demand_rows {
        for metric in row["metrics"].as_array().unwrap() {
            assert_eq!(metric["side"], "demand", "{metric}");
            assert!(metric["numerator"].is_u64());
            assert!(metric["denominator"].is_u64());
            assert!(metric["sample_size"].is_u64());
            assert_eq!(metric["formula_version"], "trend_metric_v1");
            assert_eq!(metric["sources"][0], "search_logs");
            assert_eq!(metric["window"]["code"], "7d");
        }
    }
    let supply_rows = body["supply"]["rows"].as_array().unwrap();
    assert!(supply_rows.iter().any(|row| row["group_id"] == "subtitle_zh"), "{body}");
    for row in supply_rows {
        for metric in row["metrics"].as_array().unwrap() {
            assert_eq!(metric["side"], "supply", "{metric}");
            assert_eq!(metric["sources"][0], "indexed_documents");
            assert!(metric["denominator"].is_u64());
        }
    }

    let (status, err) = h.admin("GET", "/api/admin/trends?window=bad", None).await;
    assert_eq!(status, 400, "{err}");
    assert_eq!(h.call("GET", "/api/admin/trends", None, None).await.0, 401);
}
#[tokio::test]
async fn miniapp_result_open_is_exact_idempotent_and_not_click() {
    let _ = sousou_bootstrap::ensure_tls_provider();
    let token = "123456:TEST-bot-token";
    let mut config = AppConfig::from_env();
    config.bot_endpoints = vec![BotEndpointConfig {
        token: token.to_string(),
        username: "sousou_test_bot".to_string(),
        profile_mode: BotProfileMode::FullAccess,
        companion_bot_username: None,
    }];
    config.database_url = None;
    config.admin_api_token = TOKEN.into();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let app = build_admin_router(AdminState {
        config,
        engine: engine.clone(),
        crawler,
        payment: None,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let base = format!("http://{addr}");
    let now = chrono::Utc::now();
    storage
        .upsert_document(&IndexedDocument {
            doc_id: "doc-open-1".into(),
            doc_kind: DocKind::Post,
            peer_id: -9001,
            peer_username: Some("open_peer".into()),
            peer_title: "Open Peer".into(),
            message_id: Some(1),
            url: "https://t.me/open_peer/1".into(),
            title: "MiniApp open fixture".into(),
            body: "normal searchable content for result open event".into(),
            media_codes: Vec::new(),
            media_meta: MediaMeta::default(),
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: "E".into(),
            status: PEER_STATUS_INDEXED.into(),
            gate_reason: String::new(),
            views: 0,
            forwards: 0,
            replies: 0,
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: 0,
            published_at: now,
            indexed_at: now,
        })
        .await
        .unwrap();
    let task = storage
        .create_search_task(&SearchTask {
            query_token: "task-open-token".into(),
            bot_username: "sousou_test_bot".into(),
            tg_user_id: Some(8820),
            keyword: "Rust 搜索".into(),
            status: "done".into(),
            created_at: Some(now),
            ..Default::default()
        })
        .await
        .unwrap();
    let foreign = storage
        .create_search_task(&SearchTask {
            query_token: "task-open-foreign".into(),
            bot_username: "sousou_test_bot".into(),
            tg_user_id: Some(9999),
            keyword: "Rust".into(),
            status: "done".into(),
            created_at: Some(now),
            ..Default::default()
        })
        .await
        .unwrap();
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let init = signed_init_data(token, 8820, "open_user", now_secs);
    let url = format!("{base}/api/search/result-open");
    let client = reqwest::Client::new();

    let unauthorized = client
        .post(&url)
        .json(&json!({"doc_id": "doc-open-1", "task_id": task.id}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status().as_u16(), 401);

    let missing_task = client
        .post(&url)
        .header("x-telegram-init-data", &init)
        .json(&json!({"doc_id": "doc-open-1"}))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_task.status().as_u16(), 400);

    let foreign_task = client
        .post(&url)
        .header("x-telegram-init-data", &init)
        .json(&json!({"doc_id": "doc-open-1", "task_id": foreign.id}))
        .send()
        .await
        .unwrap();
    assert_eq!(foreign_task.status().as_u16(), 403);

    let missing_doc = client
        .post(&url)
        .header("x-telegram-init-data", &init)
        .json(&json!({"doc_id": "doc-missing", "task_id": task.id}))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_doc.status().as_u16(), 404);

    for _ in 0..2 {
        let ok = client
            .post(&url)
            .header("x-telegram-init-data", &init)
            .json(&json!({"doc_id": "doc-open-1", "task_id": task.id}))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status().as_u16(), 200);
        let body: Value = ok.json().await.unwrap();
        assert_eq!(body["ok"], true, "{body}");
        assert_eq!(body["doc_id"], "doc-open-1");
        assert_eq!(body["task_id"], task.id);
    }

    let events = storage.list_traffic_events(Some(task.id), None, 50).await.unwrap();
    let opens: Vec<_> = events
        .iter()
        .filter(|e| e.event_type == TRAFFIC_EVENT_MINAPP_RESULT_OPEN)
        .collect();
    assert_eq!(opens.len(), 1, "same user+task+doc must be idempotent: {events:?}");
    let event = opens[0];
    assert_eq!(event.surface, "miniapp_result");
    assert_eq!(event.target_kind, "doc");
    assert_eq!(event.target_ref, "doc-open-1");
    assert_eq!(event.target_url, "https://t.me/open_peer/1");
    assert_eq!(event.search_task_id, Some(task.id));
    assert_eq!(event.tg_user_id, Some(8820));
    assert_eq!(event.identity_source, "telegram_init_data");
    assert_eq!(event.attribution_level, "exact");
    assert_eq!(event.query_norm, "rust 搜索");
    assert!(event
        .dedupe_key
        .as_deref()
        .unwrap_or_default()
        .starts_with("miniapp_result_open:8820:"));
    assert!(!events.iter().any(|e| e.event_type == TRAFFIC_EVENT_CLICK));
    let doc = storage.get_document("doc-open-1").await.unwrap().unwrap();
    assert_eq!(doc.clicks, 0, "result open report must not mutate doc.click learning signal");

    let timeline = storage.list_search_task_events(task.id, 20).await.unwrap();
    assert!(timeline.iter().any(|e| e.kind == TRAFFIC_EVENT_MINAPP_RESULT_OPEN));
}
