//! B01 共享索引目录：多节点 published split 聚合、同 split_id 不互相覆盖（Memory 始终运行；PG 配置时运行）。

use chrono::Utc;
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

fn split(index_name: &str, node: &str, generation: u64, state: &str) -> IndexSplit {
    IndexSplit {
        split_id: format!("{index_name}:{generation:08}"),
        index_name: index_name.to_string(),
        doc_mapping_version: LEXICAL_MAPPING_VERSION,
        uri: format!("ram://{node}/{index_name}/{generation}"),
        state: state.to_string(),
        generation,
        doc_count: generation * 10,
        created_at: Utc::now(),
        time_range: Some((100, 200)),
        tags: vec!["post".to_string()],
        maturity: state.to_string(),
        source_id: Some(42),
        node_id: Some(node.to_string()),
        shard_id: None,
        delete_opstamp: Some(generation),
        num_merge_ops: 0,
        doc_mapping_uid: format!("{index_name}:v{LEXICAL_MAPPING_VERSION}"),
    }
}

fn catalog(index_name: &str, node: &str, generation: u64, state: &str) -> IndexCatalog {
    IndexCatalog {
        index_name: index_name.to_string(),
        doc_mapping_version: LEXICAL_MAPPING_VERSION,
        active_split: Some(split(index_name, node, generation, state)),
        active_splits: Vec::new(),
        history: vec![split(index_name, node, generation.saturating_sub(1).max(1), "retired")],
        updated_at: Utc::now(),
        pending_deletes: Vec::new(),
    }
}

#[tokio::test]
async fn shared_catalog_aggregates_published_splits_per_node_and_reads_back() {
    for (name, store) in backends().await {
        let index_name = format!("sousou_lexical_test_{}", nonce());

        // 两个节点恰好有相同 split_id；共享目录不能按 split_id 误去重。
        store
            .upsert_shared_index_catalog("node-a", &catalog(&index_name, "node-a", 1, "published"))
            .await
            .unwrap();
        store
            .upsert_shared_index_catalog("node-b", &catalog(&index_name, "node-b", 1, "published"))
            .await
            .unwrap();
        // 非 published 的 active split 不进入可查询候选。
        store
            .upsert_shared_index_catalog("node-c", &catalog(&index_name, "node-c", 2, "retired"))
            .await
            .unwrap();

        let splits = store.list_shared_index_splits(&index_name).await.unwrap();
        assert_eq!(splits.len(), 2, "[{name}] published splits from both nodes");
        assert_eq!(splits[0].node_id.as_deref(), Some("node-a"), "[{name}]");
        assert_eq!(splits[1].node_id.as_deref(), Some("node-b"), "[{name}]");
        assert_eq!(splits[0].split_id, splits[1].split_id, "[{name}] same logical id");

        let got = store
            .get_shared_index_catalog("node-a", &index_name)
            .await
            .unwrap()
            .expect("node-a catalog");
        assert_eq!(got.index_name, index_name, "[{name}]");
        assert_eq!(got.active_split.unwrap().generation, 1, "[{name}]");

        // 更新 node-a 到新世代后，聚合列表只反映最新 active split。
        store
            .upsert_shared_index_catalog("node-a", &catalog(&index_name, "node-a", 2, "published"))
            .await
            .unwrap();
        let splits = store.list_shared_index_splits(&index_name).await.unwrap();
        assert_eq!(splits.len(), 2, "[{name}]");
        let a = splits
            .iter()
            .find(|s| s.node_id.as_deref() == Some("node-a"))
            .unwrap();
        assert_eq!(a.generation, 2, "[{name}] latest generation");
        assert!(store
            .list_shared_index_splits("unrelated_index")
            .await
            .unwrap()
            .is_empty());
    }
}
