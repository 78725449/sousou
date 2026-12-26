//! B07：跨节点发布锁、发布日志 + checkpoint 原子提交、失败记录与 time-to-search 指标。
//! 内存后端始终运行；PostgreSQL 后端在 TEST_DATABASE_URL + TEST_REDIS_URL 配置时运行。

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

fn nonce() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        % 1_000_000_000
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn publish_lock_metrics_checkpoint_and_retry_are_consistent() {
    for (name, store) in backends().await {
        let key = format!("test_publish_{}", nonce());
        let lock_key = PUBLISH_LOCK_KEY_LEXICAL.to_string();

        // 活跃锁阻挡其他节点；释放后 fence 递增；过期租约可被接管。
        let first = store
            .acquire_publish_lock(&lock_key, "node-a", 1)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("[{name}] first lock"));
        assert!(
            store
                .acquire_publish_lock(&lock_key, "node-b", 60)
                .await
                .unwrap()
                .is_none(),
            "[{name}] live lock must block another owner"
        );
        let metrics_locked = store.get_metrics().await.unwrap();
        assert_eq!(
            metrics_locked.active_publish_lock.as_ref().map(|l| l.owner.as_str()),
            Some("node-a"),
            "[{name}] active lock visible in metrics"
        );
        assert!(
            !store.release_publish_lock(&lock_key, "node-b").await.unwrap(),
            "[{name}] non-owner cannot release"
        );
        assert!(store.release_publish_lock(&lock_key, "node-a").await.unwrap());
        let second = store
            .acquire_publish_lock(&lock_key, "node-b", 1)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("[{name}] second lock"));
        assert!(second.fence > first.fence, "[{name}] fence must increase");
        tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
        let third = store
            .acquire_publish_lock(&lock_key, "node-c", 60)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("[{name}] stale lock takeover"));
        assert!(third.fence > second.fence, "[{name}] takeover fence must increase");
        assert!(store.release_publish_lock(&lock_key, "node-c").await.unwrap());

        // begin → 尚未写 checkpoint；finalize 才在同一逻辑提交里写 checkpoint + 指标。
        let baseline = store.get_metrics().await.unwrap().ingest;
        let publish_id = format!("pub-{}-a", nonce());
        let mut run = PublishRunSummary {
            publish_id: publish_id.clone(),
            owner_node: "node-a".into(),
            index_name: "sousou_lexical".into(),
            status: "preparing".into(),
            batch_docs: 2,
            stored_docs: 2,
            hidden_docs: 0,
            searchable_docs: 0,
            failed_docs: 0,
            checkpoint_key: Some(key.clone()),
            started_at: Some(chrono::Utc::now()),
            ..Default::default()
        };
        store.begin_publish(&run).await.unwrap();
        assert!(
            store.get_crawl_checkpoint(&key).await.unwrap().is_none(),
            "[{name}] begin_publish must not advance checkpoint"
        );
        let after_begin = store.get_metrics().await.unwrap().ingest;
        assert_eq!(
            after_begin.pending_batches,
            baseline.pending_batches + 1,
            "[{name}] pending publish visible"
        );

        run.status = "published".into();
        run.generation = 9;
        run.doc_count = 100;
        run.searchable_docs = 2;
        run.finished_at = Some(chrono::Utc::now());
        let checkpoint = CrawlCheckpoint {
            subject_key: key.clone(),
            newest_cursor: 42,
            oldest_cursor: 7,
            pending_gaps: Vec::new(),
            updated_at: None,
        };
        let finalized = store
            .finalize_publish(&run, Some(&checkpoint), &[120, 480], None)
            .await
            .unwrap();
        assert_eq!(finalized.pending_batches, baseline.pending_batches);
        assert_eq!(finalized.batches, baseline.batches + 1);
        assert_eq!(finalized.docs_received, baseline.docs_received + 2);
        assert_eq!(finalized.docs_stored, baseline.docs_stored + 2);
        assert_eq!(finalized.docs_searchable, baseline.docs_searchable + 2);
        assert_eq!(finalized.last_generation, 9);
        assert_eq!(
            finalized.time_to_search_count,
            baseline.time_to_search_count + 2
        );
        assert_eq!(
            finalized.time_to_search_sum_ms,
            baseline.time_to_search_sum_ms + 600
        );
        assert!(finalized.recent_time_to_search_ms.ends_with(&[120, 480]));
        assert_eq!(finalized.last_time_to_search_ms, Some(480));
        assert!(finalized.p95_time_to_search_ms().is_some_and(|v| v >= 480));
        assert!(finalized.average_time_to_search_ms().is_some());
        let saved = store
            .get_crawl_checkpoint(&key)
            .await
            .unwrap()
            .expect("checkpoint committed with publish");
        assert_eq!((saved.newest_cursor, saved.oldest_cursor), (42, 7));
        assert!(
            finalized
                .recent_publishes
                .iter()
                .any(|r| r.publish_id == publish_id && r.status == "published" && r.generation == 9),
            "[{name}] publish run recorded"
        );

        // 幂等：重放同一个 finalize 不重复计数。
        let replayed = store
            .finalize_publish(&run, Some(&checkpoint), &[120, 480], None)
            .await
            .unwrap();
        assert_eq!(replayed.batches, finalized.batches, "[{name}] idempotent batches");
        assert_eq!(
            replayed.docs_searchable, finalized.docs_searchable,
            "[{name}] idempotent searchable count"
        );

        // 失败的发布不推进新 checkpoint；重试以新 publish_id 成功。
        let retry_key = format!("{key}:retry");
        let failed_id = format!("pub-{}-b", nonce());
        let failed_run = PublishRunSummary {
            publish_id: failed_id.clone(),
            owner_node: "node-b".into(),
            index_name: "sousou_lexical".into(),
            status: "preparing".into(),
            batch_docs: 3,
            stored_docs: 3,
            searchable_docs: 0,
            checkpoint_key: Some(retry_key.clone()),
            started_at: Some(chrono::Utc::now()),
            ..Default::default()
        };
        store.begin_publish(&failed_run).await.unwrap();
        let failed = store
            .fail_publish(&failed_id, "tantivy commit failed")
            .await
            .unwrap();
        assert_eq!(failed.failed_batches, finalized.failed_batches + 1);
        assert_eq!(failed.pending_batches, baseline.pending_batches);
        assert_eq!(failed.last_publish_error, "tantivy commit failed");
        assert!(
            store.get_crawl_checkpoint(&retry_key).await.unwrap().is_none(),
            "[{name}] failed publish must not advance checkpoint"
        );

        let retry_id = format!("pub-{}-c", nonce());
        let mut retry_run = failed_run.clone();
        retry_run.publish_id = retry_id.clone();
        retry_run.status = "preparing".into();
        store.begin_publish(&retry_run).await.unwrap();
        retry_run.status = "published".into();
        retry_run.generation = 10;
        retry_run.searchable_docs = 3;
        retry_run.finished_at = Some(chrono::Utc::now());
        let retry_cp = CrawlCheckpoint {
            subject_key: retry_key.clone(),
            newest_cursor: 99,
            oldest_cursor: 8,
            pending_gaps: Vec::new(),
            updated_at: None,
        };
        let retried = store
            .finalize_publish(&retry_run, Some(&retry_cp), &[50, 60, 70], None)
            .await
            .unwrap();
        assert_eq!(retried.batches, finalized.batches + 1);
        assert_eq!(
            store
                .get_crawl_checkpoint(&retry_key)
                .await
                .unwrap()
                .unwrap()
                .newest_cursor,
            99
        );
        assert!(
            retried
                .recent_publishes
                .iter()
                .any(|r| r.publish_id == retry_id && r.status == "published"),
            "[{name}] retry recorded"
        );
    }
}
