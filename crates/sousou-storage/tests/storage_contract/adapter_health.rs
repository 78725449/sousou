//! RI-02 适配器健康契约：Memory 始终验证，配置 TEST_DATABASE_URL/TEST_REDIS_URL 时同一套断言验证 PostgreSQL。

use chrono::{DateTime, Duration, TimeZone, Utc};
use sousou_core::*;
use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = Arc<dyn StorageRepository>;

async fn backends() -> Vec<(&'static str, Store)> {
    let mut out: Vec<(&'static str, Store)> = vec![("memory", Arc::new(MemoryStorage::new()))];
    match (
        std::env::var("TEST_DATABASE_URL"),
        std::env::var("TEST_REDIS_URL"),
    ) {
        (Ok(db), Ok(redis)) => {
            let pg = PostgresRedisStorage::connect(&db, &redis)
                .await
                .expect("TEST_DATABASE_URL/TEST_REDIS_URL set but connection failed");
            out.push(("postgres", Arc::new(pg)));
        }
        _ => eprintln!("TEST_DATABASE_URL/TEST_REDIS_URL not set: skipping PostgreSQL backend"),
    }
    out
}

fn at(seconds: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 23, 0, 0, 0).unwrap() + Duration::seconds(seconds)
}

fn unique_key(label: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "source:{label}_{}_{}",
        nanos,
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

fn policy() -> AdapterHealthPolicy {
    AdapterHealthPolicy {
        failure_threshold: 2,
        cooldown_secs: 60,
        probe_lease_secs: 30,
    }
}

#[tokio::test]
async fn shared_health_opens_leases_one_probe_recovers_and_resets() {
    for (name, store) in backends().await {
        let key = unique_key("single_probe");
        let p = policy();

        assert_eq!(
            store.begin_adapter_call(&key, "node-a", &p, at(0)).await.unwrap(),
            AdapterCallDecision::Allow,
            "[{name}] fresh key must allow"
        );
        let first = store
            .finish_adapter_call(&key, "node-a", false, Some("timeout"), &p, at(1))
            .await
            .unwrap();
        assert_eq!(first.state, AdapterHealthState::Healthy, "[{name}]");
        assert_eq!(first.consecutive_failures, 1, "[{name}]");

        let opened = store
            .finish_adapter_call(&key, "node-a", false, Some("boom"), &p, at(2))
            .await
            .unwrap();
        assert_eq!(opened.state, AdapterHealthState::Open, "[{name}]");
        assert_eq!(opened.consecutive_failures, 2, "[{name}]");
        assert_eq!(opened.circuit_open_until, Some(at(62)), "[{name}]");
        assert_eq!(opened.last_error, "boom", "[{name}]");

        assert_eq!(
            store.begin_adapter_call(&key, "node-a", &p, at(10)).await.unwrap(),
            AdapterCallDecision::Skip { retry_after: Some(at(62)) },
            "[{name}] open circuit must skip with retry_after"
        );

        assert_eq!(
            store.begin_adapter_call(&key, "node-a", &p, at(63)).await.unwrap(),
            AdapterCallDecision::Probe,
            "[{name}] first caller after cooldown wins probe"
        );
        let half_open = store.get_adapter_health(&key).await.unwrap().expect("health row");
        assert_eq!(half_open.state, AdapterHealthState::HalfOpen, "[{name}]");
        assert_eq!(half_open.probe_owner, "node-a", "[{name}]");
        assert_eq!(half_open.probe_until, Some(at(93)), "[{name}]");

        assert_eq!(
            store.begin_adapter_call(&key, "node-b", &p, at(63)).await.unwrap(),
            AdapterCallDecision::Skip { retry_after: Some(at(93)) },
            "[{name}] second node must not get a parallel probe"
        );

        let recovered = store
            .finish_adapter_call(&key, "node-a", true, None, &p, at(64))
            .await
            .unwrap();
        assert_eq!(recovered.state, AdapterHealthState::Healthy, "[{name}]");
        assert_eq!(recovered.consecutive_failures, 0, "[{name}]");
        assert!(recovered.last_error.is_empty(), "[{name}]");
        assert_eq!(recovered.circuit_open_until, None, "[{name}]");
        assert_eq!(recovered.probe_until, None, "[{name}]");
        assert_eq!(recovered.total_successes, 1, "[{name}]");
        assert_eq!(recovered.total_failures, 2, "[{name}]");

        // 人工 reset 清掉熔断/错误，但保留历史累计，供后台审计。
        store
            .finish_adapter_call(&key, "node-a", false, Some("again-1"), &p, at(65))
            .await
            .unwrap();
        store
            .finish_adapter_call(&key, "node-a", false, Some("again-2"), &p, at(66))
            .await
            .unwrap();
        let reset = store.reset_adapter_health(&key, "admin-console").await.unwrap();
        assert_eq!(reset.state, AdapterHealthState::Healthy, "[{name}]");
        assert_eq!(reset.consecutive_failures, 0, "[{name}]");
        assert!(reset.last_error.is_empty(), "[{name}]");
        assert_eq!(reset.circuit_open_until, None, "[{name}]");
        assert_eq!(reset.last_node, "admin-console", "[{name}]");
        assert_eq!(reset.total_successes, 1, "[{name}]");
        assert_eq!(reset.total_failures, 4, "[{name}]");
        assert_eq!(
            store.begin_adapter_call(&key, "node-a", &p, at(67)).await.unwrap(),
            AdapterCallDecision::Allow,
            "[{name}] reset must immediately allow calls"
        );
    }
}

#[tokio::test]
async fn probe_failure_reopens_and_rows_are_isolated_and_sorted() {
    for (name, store) in backends().await {
        let key_a = unique_key("order_a");
        let key_b = unique_key("order_b");
        let p = policy();

        store
            .finish_adapter_call(&key_a, "node-a", true, None, &p, at(1))
            .await
            .unwrap();
        store
            .finish_adapter_call(&key_b, "node-a", false, Some("e1"), &p, at(1))
            .await
            .unwrap();
        store
            .finish_adapter_call(&key_b, "node-a", false, Some("e2"), &p, at(2))
            .await
            .unwrap();

        assert_eq!(
            store.get_adapter_health(&key_a).await.unwrap().unwrap().state,
            AdapterHealthState::Healthy,
            "[{name}] other adapter state must stay isolated"
        );
        assert_eq!(
            store.begin_adapter_call(&key_b, "node-a", &p, at(63)).await.unwrap(),
            AdapterCallDecision::Probe,
            "[{name}]"
        );
        let reopened = store
            .finish_adapter_call(&key_b, "node-a", false, Some("probe failed"), &p, at(64))
            .await
            .unwrap();
        assert_eq!(reopened.state, AdapterHealthState::Open, "[{name}]");
        assert_eq!(reopened.circuit_open_until, Some(at(124)), "[{name}]");
        assert_eq!(reopened.probe_until, None, "[{name}]");
        assert_eq!(reopened.last_error, "probe failed", "[{name}]");
        assert_eq!(
            store.begin_adapter_call(&key_b, "node-b", &p, at(100)).await.unwrap(),
            AdapterCallDecision::Skip { retry_after: Some(at(124)) },
            "[{name}]"
        );

        let rows = store.list_adapter_health().await.unwrap();
        let pos_a = rows.iter().position(|h| h.adapter_key == key_a).expect("key_a listed");
        let pos_b = rows.iter().position(|h| h.adapter_key == key_b).expect("key_b listed");
        assert!(pos_a < pos_b, "[{name}] list_adapter_health must be sorted by key");
        assert!(rows.windows(2).all(|w| w[0].adapter_key <= w[1].adapter_key), "[{name}]");
    }
}