//! B10：两节点真实拓扑闭环（writer → remote indexer → root fan-out 多个 HTTP leaf）。

use sousou_admin::{build_admin_router, AdminState};
use sousou_core::*;
use sousou_crawler::ThreeChannelCrawler;
use sousou_index::{HttpRemoteLeafClient, SearchEngine};
use sousou_storage::MemoryStorage;
use std::sync::Arc;

fn doc(peer_id: i64, msg_id: i64, body: &str) -> IndexedDocument {
    let now = chrono::Utc::now();
    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{msg_id}"),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: Some(format!("federation_{}", peer_id.unsigned_abs())),
        peer_title: format!("Federation {peer_id}"),
        message_id: Some(msg_id),
        url: format!("https://t.me/federation/{msg_id}"),
        title: "Federation topology".into(),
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

fn peer(peer_id: i64) -> TgPeer {
    let now = chrono::Utc::now();
    TgPeer {
        id: peer_id,
        username: Some(format!("federation_{}", peer_id.unsigned_abs())),
        invite_hash: None,
        peer_type: "channel".into(),
        title: format!("Federation {peer_id}"),
        about: "multi node topology fixture".into(),
        member_count: 100,
        online_count: 10,
        avg_views: 50.0,
        active_posters_ratio: 0.1,
        tgcred_score: 0.5,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw: false,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: "F".into(),
        tier_since: None,
        resident_account_id: None,
        last_crawled_msg_id: 1,
        last_message_at: Some(now),
        updated_at: now,
    }
}

async fn spawn_node(engine: Arc<SearchEngine>, token: &str) -> String {
    let mut config = AppConfig::from_env();
    config.bot_endpoints.clear();
    config.database_url = None;
    config.qdrant_url = None;
    config.admin_api_token = token.into();
    config.leaf_api_token = token.into();
    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let app = build_admin_router(AdminState {
        config,
        engine,
        crawler,
        payment: None,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind node");
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn writer_remote_indexer_and_root_fanout_over_two_http_leaves() {
    sousou_bootstrap::ensure_tls_provider();
    const TOKEN: &str = "mesh-token";

    let leaf_a = SearchEngine::new_in_memory(Arc::new(MemoryStorage::new()))
        .await
        .expect("leaf a");
    leaf_a
        .ingest_document(doc(-9921, 1, "federationalpha leaf sharedterm"))
        .await
        .expect("seed leaf a");
    let leaf_b = SearchEngine::new_in_memory(Arc::new(MemoryStorage::new()))
        .await
        .expect("leaf b");
    leaf_b
        .ingest_document(doc(-9922, 1, "federationbeta leaf sharedterm"))
        .await
        .expect("seed leaf b");

    let base_a = spawn_node(leaf_a.clone(), TOKEN).await;
    let base_b = spawn_node(leaf_b.clone(), TOKEN).await;

    // writer 节点用远端 indexer 写 leaf_a；同一 doc 并发写入两次验证幂等去重。
    let writer_storage = Arc::new(MemoryStorage::new());
    let mut writer_config = AppConfig::from_env();
    writer_config.bot_endpoints.clear();
    writer_config.database_url = None;
    writer_config.qdrant_url = None;
    writer_config.embedding_mode = EmbeddingMode::HybridHash;
    writer_config.embedding_dim = 256;
    writer_config.remote_leaves.clear();
    writer_config.remote_indexer_url = Some(base_a.clone());
    writer_config.leaf_api_token = TOKEN.into();
    let writer = SearchEngine::initialize(&writer_config, writer_storage)
        .await
        .expect("writer engine");
    let gamma = doc(-9923, 1, "federationgamma indexed sharedterm");
    let (w1, w2) = tokio::join!(writer.ingest_document(gamma.clone()), writer.ingest_document(gamma));
    w1.expect("first remote ingest");
    w2.expect("second remote ingest");

    let leaf_a_count = leaf_a
        .lexical
        .catalog_snapshot()
        .await
        .expect("leaf a catalog")
        .active_split
        .expect("leaf a active split")
        .doc_count;
    assert!(
        (2..=3).contains(&leaf_a_count),
        "duplicate remote write must not duplicate the document: {leaf_a_count}"
    );

    // root：共享 catalog 镜像两个 leaf 节点，通过真实 HTTP remote leaf fan-out。
    let root_storage = Arc::new(MemoryStorage::new());
    for p in [peer(-9921), peer(-9922), peer(-9923)] {
        root_storage.upsert_peer(&p).await.expect("root peer");
    }
    for (node_id, leaf) in [("node-a", &leaf_a), ("node-b", &leaf_b)] {
        let mut catalog = leaf
            .lexical
            .catalog_snapshot()
            .await
            .expect("leaf catalog");
        if let Some(active) = catalog.active_split.as_mut() {
            active.node_id = Some(node_id.into());
        }
        root_storage
            .upsert_shared_index_catalog(node_id, &catalog)
            .await
            .expect("shared catalog");
    }
    let peers = vec![
        RemoteLeafPeer {
            node_id: "node-a".into(),
            base_url: base_a,
        },
        RemoteLeafPeer {
            node_id: "node-b".into(),
            base_url: base_b,
        },
    ];
    let remote: Arc<dyn RemoteLeafClient> =
        Arc::new(HttpRemoteLeafClient::new(&peers, TOKEN));
    let root = SearchEngine::new_in_memory_with_remote_leaf(root_storage, Some(remote))
        .await
        .expect("root engine");
    let resp = root
        .search(SearchRequest {
            raw_query: "sharedterm".into(),
            page_size: 10,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .expect("root search");
    let ids: Vec<&str> = resp
        .hits
        .iter()
        .map(|hit| hit.document.doc_id.as_str())
        .collect();
    assert!(ids.contains(&"msg:-9921:1"), "leaf a hit missing: {ids:?}");
    assert!(ids.contains(&"msg:-9922:1"), "leaf b hit missing: {ids:?}");
    assert_eq!(
        ids.iter().filter(|id| **id == "msg:-9923:1").count(),
        1,
        "remote-indexed doc must appear once after duplicate writes: {ids:?}"
    );
    assert_eq!(resp.hits.len(), 3, "root must merge both HTTP leaves without duplicates: {ids:?}");
}