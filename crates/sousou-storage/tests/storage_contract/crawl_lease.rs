//! 采集任务租约（claim / renew / complete / 过期接管 / 阶段重入队）与 CrawlCheckpoint 双游标。
//! 内存后端始终运行；PostgreSQL 后端在 TEST_DATABASE_URL + TEST_REDIS_URL 配置时运行。

use sousou_core::*;
use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = Arc<dyn StorageRepository>;

async fn backends() -> Vec<(&'static str, Store)> {
    let mut out: Vec<(&'static str, Store)> = vec![("memory", Arc::new(MemoryStorage::new()))];
    if let (Ok(db), Ok(redis)) = (std::env::var("TEST_DATABASE_URL"), std::env::var("TEST_REDIS_URL")) {
        out.push(("postgres", Arc::new(PostgresRedisStorage::connect(&db, &redis).await.expect("connect"))));
    }
    out
}

fn nonce() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() % 1_000_000_000
}

fn task(target: &str, stage: &str, source: &str) -> CrawlTask {
    CrawlTask {
        target: target.into(),
        source: source.into(),
        priority: 90,
        submitted_by: None,
        stage: stage.into(),
        meta: Default::default(),
    }
}

async fn claim_until(store: &Store, node: &str, target: &str, lease_secs: i64) -> Option<(TaskLease, CrawlTask)> {
    for _ in 0..300 {
        match store.claim_crawl_task_for_node(node, lease_secs).await.unwrap() {
            Some((lease, t)) if t.target == target => return Some((lease, t)),
            Some(_) => continue,
            None => return None,
        }
    }
    None
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_nodes_claim_with_lease_expiry_takeover_and_stage_roundtrip() {
    for (name, store) in backends().await {
        let target = format!("@lease_chan_{}", nonce());
        let queued = task(&target, "full", "human_approved");
        assert!(store.enqueue_crawl_task(queued).await.unwrap(), "[{name}] enqueue");

        let (lease_a, got) = claim_until(&store, "node-a", &target, 1)
            .await
            .unwrap_or_else(|| panic!("[{name}] node-a claim"));
        assert_eq!(got.target, target, "[{name}]");
        assert_eq!(got.stage, "full", "[{name}] stage persisted and returned by lease claim");
        assert_eq!(lease_a.owner_node, "node-a", "[{name}]");
        assert_eq!(lease_a.attempts, 1, "[{name}]");

        // 活跃租约期内，另一个节点领不到同一任务。
        assert!(
            claim_until(&store, "node-b", &target, 60).await.is_none(),
            "[{name}] live lease must block a second node"
        );
        assert!(store.renew_crawl_task_lease(&lease_a, 1).await.unwrap(), "[{name}] owner renews");
        let wrong_owner = TaskLease::owned(lease_a.task_id, "node-b");
        assert!(!store.renew_crawl_task_lease(&wrong_owner, 30).await.unwrap(), "[{name}] non-owner cannot renew");

        // 模拟租约过期：另一个节点接管同一任务行，旧节点不能再续约。
        tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
        let (lease_b, got2) = claim_until(&store, "node-b", &target, 30)
            .await
            .unwrap_or_else(|| panic!("[{name}] node-b takeover"));
        assert_eq!(lease_b.task_id, lease_a.task_id, "[{name}] takeover claims the same task");
        assert_eq!(lease_b.owner_node, "node-b", "[{name}]");
        assert_eq!(got2.stage, "full", "[{name}]");
        assert!(
            !store.renew_crawl_task_lease(&lease_a, 30).await.unwrap(),
            "[{name}] old owner lost the lease"
        );
        assert!(
            !store.complete_crawl_task_leased(&lease_a, "indexed", None).await.unwrap(),
            "[{name}] old owner is fenced out after takeover"
        );
        assert!(
            store.complete_crawl_task_leased(&lease_b, "indexed", None).await.unwrap(),
            "[{name}] current lease owner completes"
        );

        // 已结束的目标可重新入队（人工通过后 shallow -> full 的升级路径），排队中不重复。
        let upgrade = task(&target, "full", "human_approved");
        assert!(store.enqueue_crawl_task(upgrade.clone()).await.unwrap(), "[{name}] re-enqueue after finish");
        assert!(!store.enqueue_crawl_task(upgrade).await.unwrap(), "[{name}] duplicate while queued ignored");
        let (_, again) = claim_until(&store, "node-c", &target, 30)
            .await
            .unwrap_or_else(|| panic!("[{name}] claim requeued upgrade"));
        assert_eq!(again.stage, "full", "[{name}]");
        assert_eq!(again.source, "human_approved", "[{name}]");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refresh_requeue_resets_indexed_to_shallow_but_retries_failed_full_as_full() {
    // `requeue_stale_crawls` 是全局批处理：与 crawl_queue 的同类用例串行（TD-025）。
    let _cq = crate::CRAWL_QUEUE_LOCK.lock().await;
    for (name, store) in backends().await {
        let indexed = format!("@rq_indexed_{}", nonce());
        assert!(store.enqueue_crawl_task(task(&indexed, "full", "human_approved")).await.unwrap(), "[{name}]");
        let (lease, _) = claim_until(&store, "node-rq", &indexed, 60)
            .await
            .unwrap_or_else(|| panic!("[{name}] claim indexed"));
        store.complete_crawl_task_leased(&lease, "indexed", None).await.unwrap();

        let failed = format!("@rq_failed_{}", nonce());
        assert!(store.enqueue_crawl_task(task(&failed, "full", "human_approved")).await.unwrap(), "[{name}]");
        let (lease_f, _) = claim_until(&store, "node-rq", &failed, 60)
            .await
            .unwrap_or_else(|| panic!("[{name}] claim failed"));
        store.complete_crawl_task_leased(&lease_f, "failed", Some("full collection incomplete")).await.unwrap();

        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(store.requeue_stale_crawls(0, 100_000).await.unwrap() >= 2, "[{name}] requeue");

        let (_, indexed_again) = claim_until(&store, "node-rq", &indexed, 60)
            .await
            .unwrap_or_else(|| panic!("[{name}] claim refreshed indexed"));
        assert_eq!(indexed_again.stage, "shallow", "[{name}] indexed refresh is incremental");

        let (_, failed_again) = claim_until(&store, "node-rq", &failed, 60)
            .await
            .unwrap_or_else(|| panic!("[{name}] claim retried failed full"));
        assert_eq!(failed_again.stage, "full", "[{name}] failed full retries as full");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn crawl_checkpoint_keeps_newest_and_oldest_cursors() {
    for (name, store) in backends().await {
        let key = format!("@cp_{}", nonce());
        assert!(store.get_crawl_checkpoint(&key).await.unwrap().is_none(), "[{name}]");
        store
            .upsert_crawl_checkpoint(&CrawlCheckpoint {
                subject_key: key.clone(),
                newest_cursor: 500,
                oldest_cursor: 0,
                pending_gaps: Vec::new(),
                updated_at: None,
            }, None)
            .await
            .unwrap();
        store
            .upsert_crawl_checkpoint(&CrawlCheckpoint {
                subject_key: key.clone(),
                newest_cursor: 520,
                oldest_cursor: 100,
                pending_gaps: Vec::new(),
                updated_at: None,
            }, None)
            .await
            .unwrap();
        let cp = store.get_crawl_checkpoint(&key).await.unwrap().expect("checkpoint roundtrip");
        assert_eq!(cp.newest_cursor, 520, "[{name}]");
        assert_eq!(cp.oldest_cursor, 100, "[{name}]");
        assert!(cp.updated_at.is_some(), "[{name}]");
    }
}

