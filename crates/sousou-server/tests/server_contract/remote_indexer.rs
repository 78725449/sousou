//! B09：真实 HTTP 远端 lexical indexer 端到端验证（写入 / catalog 同步 / 删除 / 鉴权）。

use sousou_admin::{build_admin_router, AdminState};
use sousou_core::*;
use sousou_crawler::ThreeChannelCrawler;
use sousou_index::SearchEngine;
use sousou_storage::MemoryStorage;
use std::sync::Arc;

fn sample_doc() -> IndexedDocument {
    let now = chrono::Utc::now();
    IndexedDocument {
        doc_id: "msg:-9911:1".into(),
        doc_kind: DocKind::Post,
        peer_id: -9911,
        peer_username: Some("remote_indexer_chan".into()),
        peer_title: "Remote Indexer Channel".into(),
        message_id: Some(1),
        url: "https://t.me/remote_indexer_chan/1".into(),
        title: "Remote indexer fanout".into(),
        body: "remoteindexerneedle searchable body for real HTTP indexer".into(),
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

fn sample_peer() -> TgPeer {
    let now = chrono::Utc::now();
    TgPeer {
        id: -9911,
        username: Some("remote_indexer_chan".into()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: "Remote Indexer Channel".into(),
        about: "real remote indexer fixture".into(),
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

#[tokio::test]
async fn writer_engine_routes_ingest_and_remove_through_real_http_indexer() {
    sousou_bootstrap::ensure_tls_provider();

    let indexer_storage = Arc::new(MemoryStorage::new());
    indexer_storage.upsert_peer(&sample_peer()).await.expect("indexer peer");
    let indexer_engine = SearchEngine::new_in_memory(indexer_storage.clone())
        .await
        .expect("indexer engine");

    let mut indexer_config = AppConfig::from_env();
    indexer_config.bot_endpoints.clear();
    indexer_config.database_url = None;
    indexer_config.admin_api_token = "indexer-token".into();
    indexer_config.leaf_api_token = "indexer-token".into();
    let crawler = ThreeChannelCrawler::new(&indexer_config, { let __idx: Arc<dyn sousou_core::IndexPort> = indexer_engine.clone(); __idx }).await;
    let app = build_admin_router(AdminState {
        config: indexer_config,
        engine: indexer_engine.clone(),
        crawler,
        payment: None,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind indexer");
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let base = format!("http://{addr}");

    let writer_storage = Arc::new(MemoryStorage::new());
    let mut writer_config = AppConfig::from_env();
    writer_config.bot_endpoints.clear();
    writer_config.database_url = None;
    writer_config.qdrant_url = None;
    writer_config.embedding_mode = EmbeddingMode::HybridHash;
    writer_config.embedding_dim = 256;
    writer_config.remote_leaves.clear();
    writer_config.remote_indexer_url = Some(base.clone());
    writer_config.leaf_api_token = "indexer-token".into();
    let writer = SearchEngine::initialize(&writer_config, writer_storage.clone())
        .await
        .expect("writer engine via remote indexer");

    writer
        .ingest_document(sample_doc())
        .await
        .expect("remote ingest");

    let resp = indexer_engine
        .search(SearchRequest {
            raw_query: "remoteindexerneedle".into(),
            page_size: 5,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .expect("indexer search");
    assert!(
        resp.hits.iter().any(|hit| hit.document.doc_id == "msg:-9911:1"),
        "remote indexer must contain the written doc: {:?}",
        resp.hits
    );

    let remote_stats = writer
        .reconcile_peer_index(Some(&[-9911]))
        .await
        .expect("remote index stats through HTTP adapter");
    assert_eq!(remote_stats.drift_peers, 0, "{remote_stats:?}");
    assert_eq!(remote_stats.db_indexed_docs, 1);
    assert_eq!(remote_stats.index_indexed_docs, 1);
    assert_eq!(remote_stats.items[0].index_latest_message_id, Some(1));

    let shared = writer_storage
        .list_shared_index_splits(LEXICAL_INDEX_NAME)
        .await
        .expect("shared catalog");
    assert!(
        shared.iter().any(|split| split.doc_count >= 1),
        "remote indexer catalog must sync to the writer's shared catalog: {shared:?}"
    );

    let report = writer
        .run_index_janitor(&RetentionPolicy {
            max_catalog_history: 2,
        })
        .await
        .expect("remote janitor");
    assert!(
        report.executed_at.is_some(),
        "remote janitor must report execution: {report:?}"
    );
    writer
        .takedown_documents(&["msg:-9911:1".to_string()])
        .await
        .expect("remote remove");
    let after = indexer_engine
        .search(SearchRequest {
            raw_query: "remoteindexerneedle".into(),
            page_size: 5,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .expect("indexer search after remove");
    assert!(
        after.hits.is_empty(),
        "removed doc must be hidden in remote indexer: {:?}",
        after.hits
    );
    let after_stats = writer
        .reconcile_peer_index(Some(&[-9911]))
        .await
        .expect("remote reconcile after takedown");
    assert_eq!(after_stats.drift_peers, 0, "{after_stats:?}");
    assert_eq!(after_stats.db_indexed_docs, 0);
    assert_eq!(after_stats.index_indexed_docs, 0);

    let unauthorized = reqwest::Client::new()
        .post(format!("{base}/api/index/lexical/upsert"))
        .json(&RemoteIndexerUpsertRequest {
            docs: vec![],
            projections: vec![],
            projected: false,
        })
        .send()
        .await
        .expect("unauthorized indexer call");
    assert_eq!(unauthorized.status().as_u16(), 401);
}