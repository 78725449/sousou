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

struct Harness {
    base: String,
    http: reqwest::Client,
    storage: Arc<MemoryStorage>,
    engine: Arc<SearchEngine>,
    crawler: Arc<ThreeChannelCrawler>,
}

impl Harness {
    async fn start() -> Self {
        // reqwest is built with rustls-no-provider: install ring once for every test client.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let mut config = AppConfig::from_env();
        config.bot_endpoints.clear();
        config.database_url = None;
        config.admin_api_token = TOKEN.into();
        config.payment_webhook_secret = HOOK_SECRET.into();
        // The legacy shared-secret webhook is off by default since EPUSDT went live;
        // this harness still exercises its validation/dedupe path.
        config.payment_legacy_webhook_enabled = true;

        let storage = Arc::new(MemoryStorage::new());
        let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
        seed_demo_ecosystem(&engine).await.unwrap();
        let crawler = ThreeChannelCrawler::new(&config, engine.clone()).await;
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
            crawler,
        }
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>, token: Option<&str>) -> (u16, Value) {
        let url = format!("{}{}", self.base, path);
        let mut req = match method {
            "GET" => self.http.get(&url),
            "POST" => self.http.post(&url),
            "PUT" => self.http.put(&url),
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

    assert_eq!(h.admin("POST", &format!("/api/admin/withdrawals/{}/paid", a.id), Some(json!({"payout_tx_hash": ""}))).await.0, 400);
    let (status, paid) = h
        .admin("POST", &format!("/api/admin/withdrawals/{}/paid", a.id), Some(json!({"payout_tx_hash": "abc123"})))
        .await;
    assert_eq!((status, paid["status"].as_str()), (200, Some("paid")));
    assert_eq!(h.admin("POST", &format!("/api/admin/withdrawals/{}/paid", a.id), Some(json!({"payout_tx_hash": "again"}))).await.0, 404);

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
    assert_eq!(peers[0]["status"], "blacklisted");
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
    let (_, mut weights) = h.call("GET", "/api/weights", None, None).await;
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
        sousou_crawler::discovery_queue::record_and_maybe_harvest(&*h.storage, &[], 50, true)
            .await
            .unwrap();
    assert_eq!(recorded, 0);
    assert_eq!(queued, 2);
    let task = h.storage.pop_crawl_task().await.unwrap().expect("queued crawl task");
    assert!(task.target.starts_with('@'));
    assert_eq!(task.source, "discovery");

    // Once queued, a second harvest finds nothing pending.
    let (_, queued_again) =
        sousou_crawler::discovery_queue::record_and_maybe_harvest(&*h.storage, &[], 50, true)
            .await
            .unwrap();
    assert_eq!(queued_again, 0);
}

#[tokio::test]
async fn federation_snapshot_menu_rankings_and_agent_roundtrip() {
    let h = Harness::start().await;

    // 1) Aggregate snapshot (section=federated) + automatic discovery-link recording.
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/federation/snapshots",
            Some(json!({
                "keyword": "星际穿越",
                "items": [
                    {"username": "@gamma_chan", "title": "Gamma", "member_count": 900},
                    {"username": "delta_group", "title": "Delta", "member_count": 40, "kind": "group"}
                ]
            })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let snap_id = body["snapshot_id"].as_i64().unwrap();
    assert!(snap_id > 0);
    assert_eq!(body["items"], 2);

    let (status, body) = h.call("GET", "/api/federation/snapshot?keyword=星际穿越", None, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["available"], true);
    assert_eq!(body["items"].as_array().unwrap().len(), 2);
    assert_eq!(body["items"][0]["username"], "gamma_chan");
    // Querying another keyword has no snapshot.
    let (_, body) = h.call("GET", "/api/federation/snapshot?keyword=nothing", None, None).await;
    assert_eq!(body["available"], false);

    // 2) Menu orchestration (menu_items) — default seeds + public read + admin upsert.
    let (status, body) = h.call("GET", "/api/menu", None, None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["menu_items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["kind"] == "ranking_index"));
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/menu-items",
            Some(json!({"slot":4,"sort":10,"label":"测试菜单","icon":"🧪","kind":"hot_keywords"})),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = h.call("GET", "/api/menu", None, None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["menu_items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["label"] == "测试菜单" && m["kind"] == "hot_keywords"));
    // Invalid kind is rejected.
    let (status, _) = h
        .admin(
            "POST",
            "/api/admin/menu-items",
            Some(json!({"slot":0,"sort":10,"label":"坏按钮","kind":"nope"})),
        )
        .await;
    assert_eq!(status, 400);

    // Multi-level menu tree: child node persisted with parent_id + body_text.
    let (_, body) = h.call("GET", "/api/menu", None, None).await;
    let me_node = body["menu_items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "builtin" && m["payload"]["page"] == "me_overview")
        .expect("seeded me_overview root node");
    assert!(me_node["parent_id"].is_null());
    let me_id = me_node["id"].as_i64().unwrap();
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/menu-items",
            Some(json!({
                "parent_id": me_id,
                "slot": 5,
                "sort": 10,
                "label": "测试子菜单",
                "icon": "🧪",
                "body_text": "<b>子菜单正文</b>",
                "kind": "submenu"
            })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["menu_item"]["parent_id"].as_i64(), Some(me_id));
    assert_eq!(body["menu_item"]["body_text"], "<b>子菜单正文</b>");
    let child_id = body["menu_item"]["id"].as_i64().unwrap();
    // Parent cycle is rejected.
    let (status, _) = h
        .admin(
            "POST",
            "/api/admin/menu-items",
            Some(json!({
                "id": me_id,
                "parent_id": child_id,
                "slot": 1,
                "sort": 20,
                "label": "我的",
                "kind": "builtin",
                "payload": {"page": "me_overview"},
                "enabled": true
            })),
        )
        .await;
    assert_eq!(status, 400);
    // Invalid builtin page is rejected.
    let (status, _) = h
        .admin(
            "POST",
            "/api/admin/menu-items",
            Some(json!({"slot": 0, "sort": 10, "label": "坏内置页", "kind": "builtin", "payload": {"page": "nope"}})),
        )
        .await;
    assert_eq!(status, 400);
    let (status, _) = h
        .admin("DELETE", &format!("/api/admin/menu-items/{child_id}"), None)
        .await;
    assert_eq!(status, 200);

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

    // 4) Agent heartbeat / lease claim / complete.
    let (status, body) = h
        .call(
            "POST",
            "/api/agent/heartbeat",
            Some(json!({"node_id":"node-1","capabilities":["tme"]})),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = h.admin("GET", "/api/admin/collector/nodes", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["nodes"].as_array().unwrap().len(), 1);

    h.storage
        .enqueue_crawl_task(CrawlTask {
            target: "@agent_target".into(),
            source: "test".into(),
            priority: 99,
            submitted_by: None,
        })
        .await
        .unwrap();
    let (status, body) = h
        .call("POST", "/api/agent/tasks/claim", Some(json!({"node_id":"node-1"})), None)
        .await;
    assert_eq!(status, 200, "{body}");
    let tid = body["task"]["id"].as_i64().unwrap();
    assert_eq!(body["task"]["target"], "@agent_target");
    let (status, body) = h
        .call(
            "POST",
            &format!("/api/agent/tasks/{tid}/complete"),
            Some(json!({"state":"indexed"})),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    // Nothing left to claim.
    let (_, body) = h
        .call("POST", "/api/agent/tasks/claim", Some(json!({"node_id":"node-1"})), None)
        .await;
    assert!(body["task"].is_null());
}

#[tokio::test]
async fn hot_keywords_count_recent_searches() {
    let h = Harness::start().await;
    for _ in 0..2 {
        let (status, _) = h
            .call("POST", "/api/search/explain", Some(json!({"query": "星际穿越"})), None)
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
async fn explain_search_accepts_sort_page_and_minor_filter() {
    let h = Harness::start().await;
    let (status, body) = h
        .call(
            "POST",
            "/api/search/explain",
            Some(json!({
                "query": "高清",
                "sort": "new",
                "page": 1,
                "page_size": 5,
                "minor_filter": true
            })),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["page"], 1);
    assert_eq!(body["page_size"], 5);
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
async fn tier_lifecycle_e_graduates_after_window_and_f_claim_upgrades_to_e() {
    let h = Harness::start().await;

    // 演示种子：1001 = web3_alpha_cn（频道, E）→ 把 E 的起始时间设为 31 天前。
    let old_e = chrono::Utc::now() - chrono::Duration::days(31);
    assert!(h.storage.set_peer_tier(1001, "E", Some(old_e)).await.unwrap());

    // 新建一个 F 档群组（已采集待认领），无既有 group_settings 以便走认领。
    let f_group = TgPeer {
        id: 8801,
        username: Some("tier_f_group".into()),
        invite_hash: None,
        peer_type: "group".into(),
        title: "F档待认领测试群".into(),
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
        status: "active".into(),
        tier: "F".into(),
        tier_since: Some(chrono::Utc::now()),
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: Some(chrono::Utc::now()),
        updated_at: chrono::Utc::now(),
    };
    h.engine.ingest_peer(f_group).await.unwrap();

    let (status, body) = h.admin("POST", "/api/admin/rankings/recompute", None).await;
    assert_eq!(status, 200, "{body}");

    // E 满 30 天自动毕业为 D：不再进新秀榜，仍在普通频道榜。
    let p1001 = h.storage.get_peer(1001).await.unwrap().unwrap();
    assert_eq!(p1001.tier, "D");
    let (status, body) = h.call("GET", "/api/rankings", None, None).await;
    assert_eq!(status, 200, "{body}");
    let rankings = body["rankings"].as_array().unwrap();
    let find = |k: &str| rankings.iter().find(|r| r["def"]["key"] == k).unwrap();
    let names = |k: &str| -> Vec<String> {
        find(k)["snapshot"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["username"].as_str().map(str::to_string))
            .collect()
    };
    assert!(names("channel").contains(&"web3_alpha_cn".to_string()), "{body}");
    assert!(!names("newcomer").contains(&"web3_alpha_cn".to_string()), "{body}");
    // F 档可被采集完成但尚未认领：不进任何榜单与新秀榜。
    assert!(!names("group").contains(&"tier_f_group".to_string()), "{body}");
    assert!(!names("newcomer").contains(&"tier_f_group".to_string()), "{body}");

    // 认领 F → E，并重新计算后进入群组榜与新秀榜（30 天从 E 起算）。
    let (status, body) = h.admin("POST", "/api/admin/peers/8801/claim", None).await;
    assert_eq!(status, 200, "{body}");
    let claimed = h.storage.get_peer(8801).await.unwrap().unwrap();
    assert_eq!(claimed.tier, "E");
    assert!(claimed.tier_since.is_some());

    let (status, body) = h.admin("POST", "/api/admin/rankings/recompute", None).await;
    assert_eq!(status, 200, "{body}");
    let (_, body) = h.call("GET", "/api/rankings", None, None).await;
    let rankings = body["rankings"].as_array().unwrap();
    let find = |k: &str| rankings.iter().find(|r| r["def"]["key"] == k).unwrap();
    let newcomer = find("newcomer");
    let item = newcomer["snapshot"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["username"] == "tier_f_group")
        .expect("claimed E group should enter newcomer board");
    assert_eq!(item["tier"], "E");
    assert_eq!(item["grade"], "E");
    let group = find("group");
    assert!(group["snapshot"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["username"] == "tier_f_group"));
}


#[tokio::test]
async fn collection_sources_tasks_and_g_tier_ingestion_flow() {
    let h = Harness::start().await;

    // 1. Channel config CRUD + validation.
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/collection-sources",
            Some(json!({
                "name": "测试搜索群",
                "kind": "search_group",
                "mode": "listen_active",
                "target": "https://t.me/collection_search_demo",
                "enabled": true,
                "priority": 20,
                "rate_limit_per_min": 6,
                "max_pages": 5,
                "reply_timeout_secs": 10,
                "parser_version": "v1",
                "bound_account": "",
                "note": "测试渠道"
            })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let source_id = body["source"]["id"].as_i64().unwrap();
    assert_eq!(body["source"]["mode"], "listen_active");

    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/collection-sources",
            Some(json!({ "name": "bad", "kind": "nope", "target": "@x" })),
        )
        .await;
    assert_eq!(status, 400, "{body}");

    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/collection-sources",
            Some(json!({
                "id": source_id,
                "name": "测试搜索群（停用）",
                "kind": "search_group",
                "mode": "listen_active",
                "target": "https://t.me/collection_search_demo",
                "enabled": false,
                "priority": 20
            })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["source"]["enabled"], false);
    // re-enable for the keyword task
    h.storage
        .upsert_collection_source(&CollectionSource {
            id: source_id,
            enabled: true,
            ..serde_json::from_value(body["source"].clone()).unwrap()
        })
        .await
        .unwrap();

    // 2. Create a task marked immediate -> high priority queued; claim -> finish -> list.
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/collection-tasks",
            Some(json!({
                "kind": "link_collect",
                "target": "@collection_link_demo",
                "trigger": "manual",
                "priority": 10,
                "immediate": true
            })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let task_id = body["task"]["id"].as_i64().unwrap();
    assert_eq!(body["task"]["state"], "queued");
    assert_eq!(body["task"]["priority"], 100);

    let claimed = h
        .storage
        .claim_collection_task(&[], "test-worker", 60)
        .await
        .unwrap()
        .expect("task claim");
    assert_eq!(claimed.id, task_id);
    assert_eq!(claimed.state, "processing");
    assert_eq!(claimed.attempts, 1);
    assert!(h
        .storage
        .finish_collection_task(task_id, "done", 3, "", Some(&json!({ "ok": true })))
        .await
        .unwrap());
    let (status, body) = h.admin("GET", "/api/admin/collection-tasks?state=done", None).await;
    assert_eq!(status, 200, "{body}");
    assert!(body["tasks"].as_array().unwrap().iter().any(|t| t["id"] == task_id));

    // 3. Keyword collection with deterministic offline adapter -> G-tier peer + card.
    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/collection-tasks",
            Some(json!({
                "kind": "keyword_collect",
                "target": "测试线索",
                "source_id": source_id,
                "trigger": "group_listen",
                "priority": 10,
                "payload": {
                    "mock_results": [
                        { "url": "@clue_alpha", "title": "Alpha 线索频道", "kind": "channel", "about": "alpha clue" },
                        { "url": "@clue_beta", "title": "Beta 线索群", "kind": "group" },
                        "https://t.me/clue_gamma"
                    ]
                }
            })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let kw_id = body["task"]["id"].as_i64().unwrap();
    // claim until we get our keyword task (queue may contain the earlier retried/done task)
    let mut claimed_kw = None;
    for _ in 0..20 {
        let Some(t) = h.storage.claim_collection_task(&[], "test-worker", 60).await.unwrap() else { break };
        if t.id == kw_id {
            claimed_kw = Some(t);
            break;
        }
    }
    let kw_task = claimed_kw.expect("keyword task claimed");
    let outcome = h.crawler.process_collection_task(&kw_task).await.unwrap();
    assert_eq!(outcome.result_count, 3, "three clue links ingested");
    assert!(h
        .storage
        .finish_collection_task(kw_id, "done", outcome.result_count, "", Some(&outcome.payload))
        .await
        .unwrap());

    let alpha = h
        .storage
        .search_peers_admin(Some("clue_alpha"), None, 10, 0)
        .await
        .unwrap()
        .into_iter()
        .find(|v| v.peer.username.as_deref() == Some("clue_alpha"))
        .expect("clue_alpha stored");
    assert_eq!(alpha.peer.tier, "G");
    assert_eq!(alpha.peer.status, "active");
    assert_eq!(alpha.peer.peer_type, "channel");

    // G-tier clue is searchable (below collected tiers handled by existing ranking test).
    let resp = h
        .engine
        .search(SearchRequest {
            raw_query: "alpha clue".into(),
            page_size: 10,
            bot_profile: BotProfileMode::FullAccess,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(resp.hits.iter().any(|d| d.document.peer_username.as_deref() == Some("clue_alpha")));

    // 4. Collection list shows provenance from task payload + category/kind filters.
    let (status, body) = h
        .admin("GET", "/api/admin/collection-list?kind=channel&q=clue_alpha", None)
        .await;
    assert_eq!(status, 200, "{body}");
    let row = body["rows"].as_array().unwrap().iter().find(|r| r["username"] == "clue_alpha").expect("row");
    assert_eq!(row["tier"], "G");
    assert_eq!(row["source"], "测试搜索群（停用）");
    assert_eq!(row["keyword"], "测试线索");
    assert_eq!(row["task_id"], kw_id);

    // 5. Clue re-ingest keeps G; clue cannot overwrite collected D resource.
    let mut g_peer = alpha.peer.clone();
    g_peer.title = "Alpha 线索频道 刷新".into();
    assert!(h.engine.ingest_peer_clue(g_peer.clone()).await.unwrap());
    let still_g = h.storage.get_peer(g_peer.id).await.unwrap().unwrap();
    assert_eq!(still_g.tier, "G");

    let mut d_peer = alpha.peer.clone();
    d_peer.id = -880_077;
    d_peer.username = Some("clue_guard_d".into());
    d_peer.title = "D 档守门频道".into();
    d_peer.tier = "D".into();
    h.engine.ingest_peer(d_peer.clone()).await.unwrap();
    assert_eq!(h.storage.get_peer(d_peer.id).await.unwrap().unwrap().tier, "D");
    let mut clue_for_d = d_peer.clone();
    clue_for_d.title = "should-not-overwrite".into();
    assert!(!h.engine.ingest_peer_clue(clue_for_d).await.unwrap());
    let unchanged = h.storage.get_peer(d_peer.id).await.unwrap().unwrap();
    assert_eq!(unchanged.tier, "D");
    assert_eq!(unchanged.title, "D 档守门频道");

    // 6. Delete source leaves tasks but nulls source_id.
    let (status, body) = h
        .admin("DELETE", &format!("/api/admin/collection-sources/{source_id}"), None)
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = h
        .admin("GET", &format!("/api/admin/collection-tasks?source_id={source_id}"), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body["tasks"].as_array().unwrap().is_empty());
    assert!(h.storage.list_collection_sources().await.unwrap().is_empty());
}


#[tokio::test]
async fn collection_worker_claims_and_completes_keyword_task() {
    let h = Harness::start().await;
    let (tx, rx) = tokio::sync::watch::channel(false);
    h.crawler.spawn_collection_workers(1, rx);

    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/collection-tasks",
            Some(json!({
                "kind": "keyword_collect",
                "target": "worker 关键词",
                "trigger": "manual",
                "priority": 10,
                "payload": {
                    "mock_results": [
                        { "url": "@worker_clue", "title": "Worker 线索频道", "about": "worker clue" }
                    ]
                }
            })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let task_id = body["task"]["id"].as_i64().unwrap();

    let mut finished = false;
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        let (_, body) = h.admin("GET", "/api/admin/collection-tasks?state=done", None).await;
        if body["tasks"].as_array().unwrap().iter().any(|t| t["id"] == task_id) {
            finished = true;
            break;
        }
    }
    let _ = tx.send(true);
    assert!(finished, "worker should claim and finish the mock keyword task");

    let clue = h
        .storage
        .search_peers_admin(Some("worker_clue"), None, 10, 0)
        .await
        .unwrap()
        .into_iter()
        .find(|v| v.peer.username.as_deref() == Some("worker_clue"))
        .expect("worker ingested G-tier clue");
    assert_eq!(clue.peer.tier, "G");
}


#[tokio::test]
async fn collection_switches_trigger_own_search_and_harvest() {
    let h = Harness::start().await;

    let (status, body) = h.admin("GET", "/api/admin/collection-switches", None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["federation_search_enabled"], true);
    assert_eq!(body["harvest_enabled"], false);

    assert!(sousou_crawler::collection::trigger_own_search(h.storage.as_ref(), "触发采集测试词")
        .await
        .unwrap()
        .is_none());

    let src = h
        .storage
        .upsert_collection_source(&CollectionSource {
            id: 0,
            name: "触发搜索群".into(),
            kind: "search_group".into(),
            mode: "active".into(),
            target: "https://t.me/trigger_search_demo".into(),
            enabled: true,
            priority: 10,
            rate_limit_per_min: 6,
            max_pages: 2,
            reply_timeout_secs: 5,
            parser_version: "v1".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    h.storage
        .upsert_crawler_account(&CrawlerAccount {
            id: "exec_1".into(),
            phone_masked: "+100".into(),
            session_path: "mem".into(),
            proxy_url: None,
            status: "healthy".into(),
            flood_wait_until: None,
            joined_groups_count: 0,
            daily_joins: 0,
            total_crawled: 0,
            health_score: 100.0,
            roles: vec!["executor".into()],
            cooldown_until: None,
        })
        .await
        .unwrap();

    let task = sousou_crawler::collection::trigger_own_search(h.storage.as_ref(), "触发采集测试词")
        .await
        .unwrap()
        .expect("own search task");
    assert_eq!(task.kind, "keyword_collect");
    assert_eq!(task.trigger, "own_search");
    assert_eq!(task.priority, 1000);

    let low = h
        .storage
        .create_collection_task(&CollectionTask {
            kind: "keyword_collect".into(),
            source_id: Some(src.id),
            target: "队列提权词".into(),
            trigger: "group_listen".into(),
            priority: 10,
            state: "queued".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let boosted = sousou_crawler::collection::trigger_own_search(h.storage.as_ref(), "队列提权词")
        .await
        .unwrap()
        .expect("boosted task");
    assert_eq!(boosted.id, low.id);
    assert_eq!(boosted.priority, 1000);
    assert_eq!(boosted.trigger, "own_search");

    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/collection-switches",
            Some(json!({ "federation_search_enabled": false })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["federation_search_enabled"], false);
    assert!(sousou_crawler::collection::trigger_own_search(h.storage.as_ref(), "关闭后不触发")
        .await
        .unwrap()
        .is_none());

    let (status, body) = h
        .admin(
            "POST",
            "/api/admin/collection-switches",
            Some(json!({ "federation_search_enabled": true, "harvest_enabled": true })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["harvest_enabled"], true);

    let kw_task = h
        .storage
        .create_collection_task(&CollectionTask {
            kind: "keyword_collect".into(),
            source_id: Some(src.id),
            target: "顺路采集词".into(),
            trigger: "manual".into(),
            priority: 10,
            state: "queued".into(),
            payload: json!({ "mock_results": [{ "url": "@harvest_alpha", "title": "Harvest Alpha" }] }),
            ..Default::default()
        })
        .await
        .unwrap();
    let outcome = h.crawler.process_collection_task(&kw_task).await.unwrap();
    assert_eq!(outcome.result_count, 1);
    assert_eq!(outcome.payload["harvest_enqueued"], 1);
    let links = h
        .storage
        .list_collection_tasks(Some("queued"), Some("link_collect"), Some(src.id), 20)
        .await
        .unwrap();
    assert!(links.iter().any(|t| {
        t.target == "@harvest_alpha" && t.trigger == "harvest" && t.parent_task_id == Some(kw_task.id)
    }));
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
        e.event_type == TRAFFIC_EVENT_CLICK
            && e.attribution_level == AttributionLevel::TokenBound.as_str()
            && e.tg_user_id == Some(owner)
    }));
}
