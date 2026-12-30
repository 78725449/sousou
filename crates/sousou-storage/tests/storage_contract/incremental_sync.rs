//! RI-03：检查点缺口、变更缓冲与租约围栏（Memory 必跑；配置测试库时同断言跑 PostgreSQL）。

use sousou_core::*;
use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = Arc<dyn StorageRepository>;

async fn backends() -> Vec<(&'static str, Store)> {
    let mut out: Vec<(&'static str, Store)> = vec![("memory", Arc::new(MemoryStorage::new()))];
    if let (Ok(db), Ok(redis)) = (std::env::var("TEST_DATABASE_URL"), std::env::var("TEST_REDIS_URL")) {
        out.push((
            "postgres",
            Arc::new(
                PostgresRedisStorage::connect(&db, &redis)
                    .await
                    .expect("TEST_DATABASE_URL/TEST_REDIS_URL set but connection failed"),
            ),
        ));
    }
    out
}

fn nonce() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() % 1_000_000_000
}

fn change(subject_key: &str, kind: CrawlSyncChangeKind, dedupe_key: &str) -> CrawlSyncChange {
    CrawlSyncChange {
        id: 0,
        subject_key: subject_key.into(),
        doc_id: format!("msg:-1:{}", dedupe_key.len()),
        message_id: Some(10),
        kind,
        payload: (kind == CrawlSyncChangeKind::Edit).then(|| serde_json::json!({"body": "edited"})),
        dedupe_key: dedupe_key.into(),
        created_at: None,
        applied_at: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn checkpoint_gaps_and_sync_change_buffer_roundtrip() {
    // `purge_crawl_sync_changes(0)`（同文件 TTL 用例）是全局批处理，会删掉刚 applied 的
    // delete 墓碑 —— 与 TTL 用例串行（TD-025，CI run 52785584774 偶发红）。
    let _cq = crate::CRAWL_QUEUE_LOCK.lock().await;
    for (name, store) in backends().await {
        let key = format!("@sync_{}", nonce());
        let gaps = vec![CrawlGap { low: 101, high: 120 }];
        assert!(store
            .upsert_crawl_checkpoint(
                &CrawlCheckpoint {
                    subject_key: key.clone(),
                    newest_cursor: 140,
                    oldest_cursor: 50,
                    pending_gaps: gaps.clone(),
                    updated_at: None,
                },
                None,
            )
            .await
            .unwrap());
        let cp = store.get_crawl_checkpoint(&key).await.unwrap().expect("checkpoint");
        assert_eq!(cp.pending_gaps, gaps, "[{name}] gap roundtrip");

        let delete = store
            .append_crawl_sync_change(&change(&key, CrawlSyncChangeKind::Delete, &format!("del:{key}")))
            .await
            .unwrap();
        assert!(delete.id > 0, "[{name}] server-assigned id");
        assert!(delete.created_at.is_some(), "[{name}] created_at");
        let dup = store
            .append_crawl_sync_change(&change(&key, CrawlSyncChangeKind::Delete, &format!("del:{key}")))
            .await
            .unwrap();
        assert_eq!(dup.id, delete.id, "[{name}] dedupe_key idempotent");

        let edit = store
            .append_crawl_sync_change(&change(&key, CrawlSyncChangeKind::Edit, &format!("edit:{key}")))
            .await
            .unwrap();
        let pending = store.list_pending_crawl_sync_changes(&key, 10).await.unwrap();
        assert_eq!(pending.len(), 2, "[{name}] pending changes");
        assert_eq!(pending[0].id, delete.id, "[{name}] ordered by id");
        assert_eq!(pending[1].id, edit.id, "[{name}] ordered by id");
        assert_eq!(pending[1].kind, CrawlSyncChangeKind::Edit, "[{name}] kind roundtrip");
        assert!(pending[1].payload.is_some(), "[{name}] payload roundtrip");

        let marked = store
            .mark_crawl_sync_changes_applied(&key, &[delete.id])
            .await
            .unwrap();
        assert_eq!(marked, 1, "[{name}] mark one applied");
        let pending = store.list_pending_crawl_sync_changes(&key, 10).await.unwrap();
        assert_eq!(pending.len(), 1, "[{name}] applied hidden from pending");
        assert_eq!(pending[0].kind, CrawlSyncChangeKind::Edit, "[{name}]");

        let deletions = store.list_crawl_sync_deletions(&key).await.unwrap();
        assert_eq!(deletions.len(), 1, "[{name}] delete tombstone retained after apply");
        assert_eq!(deletions[0].doc_id, delete.doc_id, "[{name}]");
    }
}

async fn claim_target(store: &Store, node: &str, target: &str) -> (TaskLease, CrawlTask) {
    for _ in 0..500 {
        match store.claim_crawl_task_for_node(node, 60).await.unwrap() {
            Some((lease, task)) if task.target == target => return (lease, task),
            Some(_) => continue,
            None => break,
        }
    }
    panic!("failed to claim {target}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_lease_cannot_advance_checkpoint_or_finalize_publish() {
    for (name, store) in backends().await {
        let target = format!("@fence_{}", nonce());
        let key = target.clone();
        assert!(store
            .enqueue_crawl_task(CrawlTask {
                target: target.clone(),
                source: CrawlSource::Admin,
                priority: 99,
                submitted_by: None,
                stage: "shallow".into(),
                meta: Default::default(),
            })
            .await
            .unwrap());
        let (lease, _) = claim_target(&store, "node-a", &target).await;
        let stale = TaskLease {
            task_id: lease.task_id,
            owner_node: "node-b".into(),
            lease_until: lease.lease_until,
            attempts: lease.attempts,
        };
        let cp = CrawlCheckpoint {
            subject_key: key.clone(),
            newest_cursor: 10,
            oldest_cursor: 0,
            pending_gaps: vec![CrawlGap { low: 11, high: 20 }],
            updated_at: None,
        };
        assert!(
            !store.upsert_crawl_checkpoint(&cp, Some(&stale)).await.unwrap(),
            "[{name}] stale owner rejected"
        );
        assert!(store.get_crawl_checkpoint(&key).await.unwrap().is_none(), "[{name}] no unauthorized checkpoint");
        assert!(
            store.upsert_crawl_checkpoint(&cp, Some(&lease)).await.unwrap(),
            "[{name}] current lease can advance checkpoint"
        );

        let run = PublishRunSummary {
            publish_id: format!("fence-{}", nonce()),
            owner_node: "node-a".into(),
            index_name: "sousou_lexical".into(),
            status: "published".into(),
            ..Default::default()
        };
        let cp2 = CrawlCheckpoint { newest_cursor: 30, ..cp.clone() };
        let err = store
            .finalize_publish(&run, Some(&cp2), &[10], Some(&stale))
            .await
            .unwrap_err();
        assert!(matches!(err, SousouError::Crawler(_)), "[{name}] stale finalize returns lease error");
        assert_eq!(
            store.get_crawl_checkpoint(&key).await.unwrap().unwrap().newest_cursor,
            10,
            "[{name}] stale finalize did not move checkpoint"
        );
        store
            .finalize_publish(&run, Some(&cp2), &[10], Some(&lease))
            .await
            .unwrap();
        let saved = store.get_crawl_checkpoint(&key).await.unwrap().unwrap();
        assert_eq!(saved.newest_cursor, 30, "[{name}] current lease finalizes");
        assert_eq!(saved.pending_gaps, vec![CrawlGap { low: 11, high: 20 }], "[{name}] gaps persisted");
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn purge_crawl_sync_changes_only_removes_expired_applied_rows() {
    // 全局批处理：与同文件的 checkpoint 用例串行（TD-025）。
    let _cq = crate::CRAWL_QUEUE_LOCK.lock().await;
    for (name, store) in backends().await {
        let key = format!("@purge_{}", nonce());

        // ① 已应用变更：过期后应被清理。
        let applied = store
            .append_crawl_sync_change(&change(
                &key,
                CrawlSyncChangeKind::Delete,
                &format!("purge-applied-{}", nonce()),
            ))
            .await
            .unwrap();
        store
            .mark_crawl_sync_changes_applied(&key, &[applied.id])
            .await
            .unwrap();

        // ② 未应用变更：即使过期也必须留着（否则事件丢失）。
        let pending = store
            .append_crawl_sync_change(&change(
                &key,
                CrawlSyncChangeKind::Edit,
                &format!("purge-pending-{}", nonce()),
            ))
            .await
            .unwrap();

        // older_than_days = 0 → cutoff = now，刚创建的行也视为过期。
        let purged = store.purge_crawl_sync_changes(0).await.unwrap();
        assert!(purged >= 1, "[{name}] applied row was purged (got {purged})");

        let still_pending = store
            .list_pending_crawl_sync_changes(&key, 10)
            .await
            .unwrap();
        assert!(
            still_pending.iter().any(|c| c.id == pending.id),
            "[{name}] unapplied change survives TTL cleanup"
        );
        let tombstones = store.list_crawl_sync_deletions(&key).await.unwrap();
        assert!(
            tombstones.iter().all(|c| c.id != applied.id),
            "[{name}] expired applied tombstone is gone"
        );

        // 大 TTL 不清理任何东西。
        let nothing = store.purge_crawl_sync_changes(3650).await.unwrap();
        assert_eq!(nothing, 0, "[{name}] long TTL keeps rows");
    }
}
