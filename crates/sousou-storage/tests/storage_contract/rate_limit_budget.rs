//! D03 共享限速预算：双节点共享租约、冷却/flood wait、日计数（Memory 始终运行；PG 配置时运行）。

use chrono::{Duration, Utc};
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

#[tokio::test]
async fn shared_budget_coordinates_two_nodes_lease_usage_flood_wait() {
    for (name, store) in backends().await {
        let key = format!("test:account:{}", nonce());
        let now = Utc::now();
        let lease_until = now + Duration::seconds(30);

        // Node A claims the account; Node B cannot while the lease is live.
        let claimed = store
            .try_claim_rate_limit_budget(&key, "node-a", lease_until, now)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("[{name}] node-a claim"));
        assert_eq!(claimed.owner.as_deref(), Some("node-a"), "[{name}]");
        assert!(
            store
                .try_claim_rate_limit_budget(&key, "node-b", lease_until, now)
                .await
                .unwrap()
                .is_none(),
            "[{name}] node-b must not steal a live lease"
        );

        // Usage counters are shared; non-owner cannot update, owner can, values visible elsewhere.
        let mut used = claimed.clone();
        used.window_day = Some(now.date_naive());
        used.window_count = 3;
        used.last_used_at = Some(now);
        assert!(
            !store
                .update_rate_limit_budget_usage(&used, "node-b")
                .await
                .unwrap(),
            "[{name}] non-owner usage update rejected"
        );
        assert!(
            store
                .update_rate_limit_budget_usage(&used, "node-a")
                .await
                .unwrap(),
            "[{name}] owner usage update"
        );
        let listed = store
            .list_rate_limit_budgets()
            .await
            .unwrap()
            .into_iter()
            .find(|b| b.key == key)
            .expect("budget row");
        assert_eq!(listed.window_count, 3, "[{name}]");
        assert_eq!(listed.owner.as_deref(), Some("node-a"), "[{name}]");

        // Owner releases and writes cooldown; values visible to the other node.
        let mut released = used.clone();
        released.cooldown_until = Some(now + Duration::seconds(25));
        released.owner = None;
        released.lease_until = None;
        assert!(
            !store
                .release_rate_limit_budget(&released, "node-b")
                .await
                .unwrap(),
            "[{name}] non-owner release rejected"
        );
        assert!(
            store
                .release_rate_limit_budget(&released, "node-a")
                .await
                .unwrap(),
            "[{name}] owner release"
        );
        let listed = store
            .list_rate_limit_budgets()
            .await
            .unwrap()
            .into_iter()
            .find(|b| b.key == key)
            .expect("budget row");
        assert!(listed.owner.is_none(), "[{name}] lease cleared");
        assert!(
            listed.cooldown_until.is_some_and(|t| t > now),
            "[{name}] cooldown shared"
        );
        assert_eq!(listed.window_count, 3, "[{name}] usage retained");

        // After the lease window expires another node can take over.
        let later = now + Duration::seconds(40);
        let claimed_b = store
            .try_claim_rate_limit_budget(&key, "node-b", later + Duration::seconds(30), later)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("[{name}] node-b takeover after expiry"));
        assert_eq!(claimed_b.owner.as_deref(), Some("node-b"), "[{name}]");
        let mut b_release = claimed_b.clone();
        b_release.owner = None;
        b_release.lease_until = None;
        b_release.status = "healthy".into();
        assert!(
            store
                .release_rate_limit_budget(&b_release, "node-b")
                .await
                .unwrap()
        );

        // Platform flood wait blocks all nodes until it expires (hard wait).
        store
            .update_rate_limit_budget_limits(
                &key,
                "flood_wait",
                None,
                Some(later + Duration::seconds(60)),
            )
            .await
            .unwrap();
        assert!(
            store
                .try_claim_rate_limit_budget(&key, "node-c", later + Duration::seconds(120), later)
                .await
                .unwrap()
                .is_none(),
            "[{name}] flood wait blocks"
        );
        let after = later + Duration::seconds(61);
        let recovered = store
            .try_claim_rate_limit_budget(&key, "node-c", after + Duration::seconds(30), after)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("[{name}] expired flood wait cleared"));
        assert_eq!(recovered.status, "healthy", "[{name}]");
        assert_eq!(recovered.owner.as_deref(), Some("node-c"), "[{name}]");
    }
}
