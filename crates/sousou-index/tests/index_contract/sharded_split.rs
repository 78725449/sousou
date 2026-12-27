//! B12：物理分片验证——每节点 2 个独立 Tantivy shard 发布独立 IndexSplit，
//! 共享 catalog 聚合、split 级路由与整源合并。

use sousou_core::*;
use sousou_index::{HybridVectorStore, MultiBackendEmbedder, SearchEngine, ShardedLexicalIndex, VectorIndex};
use sousou_storage::MemoryStorage;
use std::sync::Arc;

fn doc(i: i64, body: &str) -> IndexedDocument {
    let now = chrono::Utc::now();
    let peer_id = -1200 - i;
    IndexedDocument {
        doc_id: format!("msg:{peer_id}:1"),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: Some(format!("shard_peer_{i}")),
        peer_title: format!("Shard Peer {i}"),
        message_id: Some(1),
        url: format!("https://t.me/shard_peer_{i}/1"),
        title: "Sharded physical split".into(),
        body: body.into(),
        media_codes: vec![],
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: "F".into(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: 10,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: now,
        indexed_at: now,
    }
}

#[tokio::test]
async fn sharded_index_publishes_physical_splits_and_merges_queries() {
    let storage = Arc::new(MemoryStorage::new());
    let sharded = Arc::new(ShardedLexicalIndex::open(None, 2).expect("open 2 shards"));
    let embedder = MultiBackendEmbedder::new_feature_hash(256);
    let vector = Arc::new(
        HybridVectorStore::connect_or_fallback(None, "sharded_test", 256).await,
    );
    let lexical_port: Arc<dyn sousou_index::LexicalIndex> = sharded.clone();
    let vector_port: Arc<dyn VectorIndex> = vector.clone();
    let sources: Vec<Arc<dyn CandidateSource>> = vec![sharded.clone(), vector.clone()];
    let weights: SharedWeights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
    let engine = SearchEngine::from_ports(
        storage.clone(),
        embedder,
        lexical_port,
        vector_port,
        sources,
        weights,
        None,
    )
    .await
    .expect("engine from sharded port");

    let unique_words = ["aurora", "bamboo", "cactus", "dolphin", "ember", "falcon", "granite", "harbor"];
    for (i, word) in unique_words.iter().enumerate() {
        let body = format!("sharedterm shardphysical {word} {word} {word} {word} {word} {word}");
        engine
            .ingest_document(doc(i as i64, &body))
            .await
            .expect("ingest");
    }

    let catalog = engine
        .lexical
        .catalog_snapshot()
        .await
        .expect("aggregated catalog");
    assert_eq!(catalog.active_splits.len(), 2, "two physical shard splits must publish: {catalog:?}");
    assert_ne!(catalog.active_splits[0].split_id, catalog.active_splits[1].split_id);
    assert!(catalog.active_splits.iter().all(|split| split.shard_id.is_some()));
    assert_eq!(
        catalog
            .active_splits
            .iter()
            .map(|split| split.doc_count)
            .sum::<u64>(),
        8
    );

    let shared = storage
        .list_shared_index_splits(LEXICAL_INDEX_NAME)
        .await
        .expect("shared catalog");
    assert_eq!(shared.len(), 2, "shared catalog must expose both shard splits: {shared:?}");
    assert!(shared.iter().all(|split| split.node_id.is_some()));

    let resp = engine
        .search(SearchRequest {
            raw_query: "sharedterm".into(),
            page_size: 20,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .expect("search across shards");
    let ids: Vec<&str> = resp.hits.iter().map(|hit| hit.document.doc_id.as_str()).collect();
    assert_eq!(resp.hits.len(), 8, "search must merge both shards without duplicates: {ids:?}");

    // split 级召回只扫描对应的 shard，不扫描另一片。
    let split_zero = catalog
        .active_splits
        .iter()
        .find(|split| split.shard_id.as_deref() == Some("shard-0"))
        .expect("shard-0 split");
    let split_hits = engine
        .retrieve_local_leaf_for_split(
            &split_zero.split_id,
            &HydratedQuery {
                raw_query: "sharedterm".into(),
                normalized_text: "sharedterm".into(),
                ..Default::default()
            },
            &SearchRequest {
                raw_query: "sharedterm".into(),
                page_size: 20,
                record_search_log: false,
                ..Default::default()
            },
            20,
        )
        .await
        .expect("split routed retrieval");
    assert!(!split_hits.is_empty());
    assert!(
        split_hits.len() < 8,
        "split retrieval must not scan the other physical shard: {split_hits:?}"
    );

    let ids: Vec<String> = (0..8).map(|i| doc(i, "").doc_id).collect();
    engine.takedown_documents(&ids).await.expect("takedown across shards");
    let after = engine
        .search(SearchRequest {
            raw_query: "sharedterm".into(),
            page_size: 20,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .expect("search after takedown");
    assert!(after.hits.is_empty(), "removed docs must be gone from all shards: {:?}", after.hits);
}

#[tokio::test]
async fn search_engine_initialize_wires_configured_shards() {
    let dir = std::env::temp_dir().join(format!("sousou_shards_init_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = AppConfig::from_env();
    config.lexical_shards = 2;
    config.tantivy_index_dir = dir.to_string_lossy().to_string();
    config.qdrant_url = None;
    config.database_url = None;
    config.embedding_mode = EmbeddingMode::HybridHash;
    config.embedding_dim = 256;
    config.remote_leaves.clear();
    config.remote_indexer_url = None;
    config.seed_demo_data = false;
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::initialize(&config, storage)
        .await
        .expect("initialize sharded engine");
    for (i, word) in ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"]
        .iter()
        .enumerate()
    {
        let body = format!("initializedshards {word} {word} {word} {word}");
        engine
            .ingest_document(doc(i as i64, &body))
            .await
            .expect("ingest sharded");
    }
    let catalog = engine
        .lexical
        .catalog_snapshot()
        .await
        .expect("sharded catalog");
    assert_eq!(catalog.active_splits.len(), 2, "both configured shards must publish: {catalog:?}");
    assert!(dir.join("shard-0").is_dir());
    assert!(dir.join("shard-1").is_dir());
    let _ = std::fs::remove_dir_all(&dir);
}