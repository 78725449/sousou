//! E02 搜索副作用：轻/重分类、持久化队列延后执行、重试与可观测指标。

use chrono::Utc;
use serde_json::json;
use sousou_core::side_effect::*;
use sousou_core::*;
use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = Arc<dyn StorageRepository>;

static SIDE_EFFECT_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn backends() -> Vec<(&'static str, Store)> {
    let mut out: Vec<(&'static str, Store)> = vec![("memory", Arc::new(MemoryStorage::new()))];
    if let (Ok(db), Ok(redis)) = (
        std::env::var("TEST_DATABASE_URL"),
        std::env::var("TEST_REDIS_URL"),
    ) {
        out.push((
            "postgres",
            Arc::new(
                PostgresRedisStorage::connect(&db, &redis)
                    .await
                    .expect("connect"),
            ),
        ));
    }
    out
}

fn nonce() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        % 100_000_000
}

fn peer(id: i64, username: String) -> TgPeer {
    TgPeer {
        id,
        username: Some(username),
        invite_hash: None,
        peer_type: "channel".into(),
        title: "SideEffect Test".into(),
        about: String::new(),
        member_count: 100,
        online_count: 0,
        avg_views: 0.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.0,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw: false,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: "E".into(),
        tier_since: None,
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: Utc::now(),
    }
}

#[tokio::test]
async fn deferred_batch_is_applied_by_worker_and_metrics_are_visible() {
    let _guard = SIDE_EFFECT_TEST_LOCK.lock().await;
    for (name, store) in backends().await {
        let id = nonce() as i64;
        let peer_id = -(800_000_000 + id);
        let uid = 900_000_000 + id;
        let doc_id = format!("side-effect-doc-{id}");
        let keyword = format!("sideeffectkw{id}");
        let category = store
            .list_hot_categories()
            .await
            .unwrap()
            .into_iter()
            .next()
            .expect("builtin hot category");
        store.upsert_peer(&peer(peer_id, format!("side_effect_{id}"))).await.unwrap();
        store
            .set_peer_hot_category(peer_id, Some(category.id))
            .await
            .unwrap();

        let batch = SearchSideEffectBatch {
            hot_keyword: Some(HotKeywordVote {
                keyword: keyword.clone(),
                peer_ids: vec![peer_id],
                nsfw_peer_ids: vec![],
            }),
            events: vec![TrafficEvent {
                event_type: TRAFFIC_EVENT_SERVED.into(),
                tg_user_id: Some(uid),
                surface: "test_side_effect".into(),
                target_kind: "doc".into(),
                target_ref: doc_id.clone(),
                target_url: "https://t.me/test/1".into(),
                dedupe_key: Some(format!("side_effect_test:{doc_id}")),
                ..Default::default()
            }],
        };
        let job = enqueue_side_effect_batch(store.as_ref(), &batch).await.unwrap();
        assert_eq!(job.job_kind, SIDE_EFFECT_JOB_KIND, "[{name}]");
        assert_eq!(job.bot_username, SIDE_EFFECT_QUEUE_BOT, "[{name}]");

        // 入队后、worker 执行前：重型写入尚未发生，响应不被拖累。
        let before_events = store.list_traffic_events(None, None, 5000).await.unwrap();
        assert!(
            !before_events.iter().any(|e| e.target_ref == doc_id),
            "[{name}] traffic event must wait for worker"
        );
        let before_meta = store.list_hot_keyword_meta(5000).await.unwrap();
        assert!(
            !before_meta
                .iter()
                .any(|m| normalize_keyword(&m.keyword) == normalize_keyword(&keyword)),
            "[{name}] hot keyword vote must wait for worker"
        );
        let metrics_before = store.get_metrics().await.unwrap().side_effect;
        assert!(metrics_before.queued >= 1, "[{name}] {metrics_before:?}");

        let drained = process_due_side_effect_jobs(store.as_ref(), "side-effect-test", 32)
            .await
            .unwrap();
        assert!(drained.processed >= 1, "[{name}] {drained:?}");

        let after_events = store.list_traffic_events(None, None, 5000).await.unwrap();
        assert!(
            after_events
                .iter()
                .any(|e| e.target_ref == doc_id && e.surface == "test_side_effect"),
            "[{name}] traffic event applied by worker"
        );
        let after_meta = store.list_hot_keyword_meta(5000).await.unwrap();
        let meta = after_meta
            .iter()
            .find(|m| normalize_keyword(&m.keyword) == normalize_keyword(&keyword))
            .unwrap_or_else(|| panic!("[{name}] hot keyword meta applied by worker"));
        assert_eq!(meta.category_id, Some(category.id), "[{name}]");
        let metrics_after = store.get_metrics().await.unwrap().side_effect;
        assert!(metrics_after.done >= 1, "[{name}] {metrics_after:?}");
    }
}

#[tokio::test]
async fn invalid_payload_is_retried_and_error_is_observable() {
    let _guard = SIDE_EFFECT_TEST_LOCK.lock().await;
    for (name, store) in backends().await {
        let bad = BotJob {
            bot_username: SIDE_EFFECT_QUEUE_BOT.into(),
            chat_id: 0,
            job_kind: SIDE_EFFECT_JOB_KIND.into(),
            payload: json!({"hot_keyword": {"keyword": 123}}),
            run_at: Utc::now(),
            ..Default::default()
        };
        let job = store.enqueue_bot_job(&bad).await.unwrap();
        let drained = process_due_side_effect_jobs(store.as_ref(), "side-effect-test", 64)
            .await
            .unwrap();
        assert!(drained.retried >= 1, "[{name}] {drained:?}");
        let metrics = store.get_metrics().await.unwrap().side_effect;
        assert!(
            metrics.last_error.contains("invalid side effect payload"),
            "[{name}] failure must be observable: {metrics:?}"
        );
        assert!(metrics.queued >= 1, "[{name}] job should be queued for retry: {metrics:?}");
        let _ = job.id;
    }
}
