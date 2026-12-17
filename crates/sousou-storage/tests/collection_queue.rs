//! Collection sources + unified task queue lifecycle (PostgreSQL runs when
//! TEST_DATABASE_URL and TEST_REDIS_URL are set; use a throwaway database).

use sousou_core::*;
use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = Arc<dyn StorageRepository>;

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn collection_sources_and_tasks_roundtrip() {
    for (name, store) in backends().await {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            % 1_000_000_000;
        let src_name = format!("collect-src-{nonce}");

        let created = store
            .upsert_collection_source(&CollectionSource {
                id: 0,
                name: src_name.clone(),
                kind: "search_group".into(),
                mode: "listen_active".into(),
                target: format!("https://t.me/collect_demo_{nonce}"),
                enabled: true,
                priority: 30,
                rate_limit_per_min: 8,
                max_pages: 12,
                reply_timeout_secs: 20,
                parser_version: "v1".into(),
                bound_account: Some("acct-1".into()),
                note: "roundtrip".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(created.id > 0, "[{name}]");
        assert!(created.created_at.is_some(), "[{name}]");
        assert!(created.updated_at.is_some(), "[{name}]");
        let created_at = created.created_at;

        let updated = store
            .upsert_collection_source(&CollectionSource {
                name: format!("{src_name}-v2"),
                enabled: false,
                bound_account: None,
                ..created.clone()
            })
            .await
            .unwrap();
        assert_eq!(updated.id, created.id, "[{name}]");
        assert_eq!(updated.name, format!("{src_name}-v2"), "[{name}]");
        assert!(!updated.enabled, "[{name}]");
        assert_eq!(updated.bound_account, None, "[{name}]");
        assert_eq!(
            updated.created_at, created_at,
            "[{name}] created_at preserved"
        );

        let listed = store.list_collection_sources().await.unwrap();
        assert!(
            listed
                .iter()
                .any(|s| s.id == created.id && s.name == updated.name),
            "[{name}]"
        );

        let mk = |target: &str, priority: i32| CollectionTask {
            id: 0,
            kind: "keyword_collect".into(),
            source_id: Some(created.id),
            target: target.into(),
            trigger: "manual".into(),
            priority,
            state: "queued".into(),
            payload: serde_json::json!({ "keyword": target }),
            ..Default::default()
        };
        let low = store
            .create_collection_task(&mk(&format!("low_{nonce}"), 5))
            .await
            .unwrap();
        let high = store
            .create_collection_task(&mk(&format!("high_{nonce}"), 90))
            .await
            .unwrap();
        let mid = store
            .create_collection_task(&mk(&format!("mid_{nonce}"), 20))
            .await
            .unwrap();
        assert!(
            low.id > 0 && high.id > low.id && mid.id > high.id,
            "[{name}]"
        );

        let by_source = store
            .list_collection_tasks(None, None, Some(created.id), 100)
            .await
            .unwrap();
        let positions: Vec<i32> = by_source
            .iter()
            .filter(|t| [low.id, high.id, mid.id].contains(&t.id))
            .map(|t| t.priority)
            .collect();
        assert_eq!(positions, vec![90, 20, 5], "[{name}] priority order");

        // Claim highest priority among our tasks (skip unrelated queued rows in shared PG).
        let mut claimed = None;
        for _ in 0..200 {
            let Some(t) = store
                .claim_collection_task(&[String::from("keyword_collect")], "storage-test", 60)
                .await
                .unwrap()
            else {
                break;
            };
            if t.id == high.id {
                claimed = Some(t);
                break;
            }
        }
        let claimed = claimed.expect("high priority task claimed");
        assert_eq!(claimed.state, "processing", "[{name}]");
        assert_eq!(claimed.attempts, 1, "[{name}]");
        assert_eq!(
            claimed.lease_owner.as_deref(),
            Some("storage-test"),
            "[{name}]"
        );

        assert!(
            store
                .finish_collection_task(high.id, "failed", 0, "boom", None)
                .await
                .unwrap(),
            "[{name}]"
        );
        let failed = store
            .list_collection_tasks(
                Some("failed"),
                Some("keyword_collect"),
                Some(created.id),
                50,
            )
            .await
            .unwrap();
        let failed_row = failed.iter().find(|t| t.id == high.id).expect("failed row");
        assert_eq!(failed_row.error, "boom", "[{name}]");
        assert!(failed_row.finished_at.is_some(), "[{name}]");

        let boosted = store
            .boost_collection_task(mid.id, "own_search", 500)
            .await
            .unwrap()
            .expect("queued task can be boosted");
        assert_eq!(boosted.priority, 500, "[{name}]");
        assert_eq!(boosted.trigger, "own_search", "[{name}]");
        assert!(store.boost_collection_task(high.id, "own_search", 999).await.unwrap().is_none(), "[{name}] processing task is not preempted");

        let requeued = store
            .retry_collection_task(high.id)
            .await
            .unwrap()
            .expect("retry row");
        assert_eq!(requeued.state, "queued", "[{name}]");
        assert_eq!(requeued.error, "", "[{name}]");
        assert!(requeued.finished_at.is_none(), "[{name}]");

        let claimed2 = {
            let mut found = None;
            for _ in 0..200 {
                let Some(t) = store
                    .claim_collection_task(&[String::from("keyword_collect")], "storage-test", 60)
                    .await
                    .unwrap()
                else {
                    break;
                };
                if t.id == high.id {
                    found = Some(t);
                    break;
                }
            }
            found.expect("retried task claimed again")
        };
        assert_eq!(claimed2.attempts, 2, "[{name}]");
        let done_payload = serde_json::json!({ "result_peer_ids": [1, 2], "keyword": "k" });
        assert!(
            store
                .finish_collection_task(high.id, "done", 2, "", Some(&done_payload))
                .await
                .unwrap(),
            "[{name}]"
        );
        let done = store
            .list_collection_tasks(Some("done"), None, Some(created.id), 50)
            .await
            .unwrap();
        let done_row = done.iter().find(|t| t.id == high.id).expect("done row");
        assert_eq!(done_row.result_count, 2, "[{name}]");
        assert_eq!(done_row.payload["keyword"], "k", "[{name}]");

        // Deleting the source keeps tasks and clears source_id.
        assert!(
            store.delete_collection_source(created.id).await.unwrap(),
            "[{name}]"
        );
        assert!(
            !store.delete_collection_source(created.id).await.unwrap(),
            "[{name}]"
        );
        let orphan = store
            .list_collection_tasks(Some("done"), None, None, 500)
            .await
            .unwrap();
        let orphan_row = orphan
            .iter()
            .find(|t| t.id == high.id)
            .expect("task survives source deletion");
        assert_eq!(orphan_row.source_id, None, "[{name}]");
    }
}
