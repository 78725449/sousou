//! B08：真实 HTTP 远端 leaf 检索端到端验证（共享 catalog 路由 + 鉴权 + root 合并）。

use sousou_admin::{build_admin_router, AdminState};
use sousou_core::*;
use sousou_crawler::ThreeChannelCrawler;
use sousou_index::{HttpRemoteLeafClient, SearchEngine};
use sousou_storage::MemoryStorage;
use std::sync::Arc;

fn sample_doc() -> IndexedDocument {
    let now = chrono::Utc::now();
    IndexedDocument {
        doc_id: "msg:-9901:1".into(),
        doc_kind: DocKind::Post,
        peer_id: -9901,
        peer_username: Some("remote_leaf_chan".into()),
        peer_title: "Remote Leaf Channel".into(),
        message_id: Some(1),
        url: "https://t.me/remote_leaf_chan/1".into(),
        title: "Remote leaf fanout".into(),
        body: "remoteleafneedle searchable body for real HTTP leaf".into(),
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
        id: -9901,
        username: Some("remote_leaf_chan".into()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: "Remote Leaf Channel".into(),
        about: "real remote leaf fixture".into(),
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
async fn root_search_fans_out_to_real_http_remote_leaf() {
    sousou_bootstrap::ensure_tls_provider();

    let leaf_storage = Arc::new(MemoryStorage::new());
    let leaf_engine = SearchEngine::new_in_memory(leaf_storage.clone())
        .await
        .expect("leaf engine");
    leaf_engine
        .ingest_document(sample_doc())
        .await
        .expect("leaf ingest");

    // 将 leaf 节点共享目录挂到 root 的共享事实层；node_id 与 root 本地身份区分，触发远程路由。
    let root_storage = Arc::new(MemoryStorage::new());
    root_storage.upsert_peer(&sample_peer()).await.expect("root peer");
    let mut catalog = leaf_engine
        .lexical
        .catalog_snapshot()
        .await
        .expect("leaf lexical catalog");
    let active = catalog.active_split.as_mut().expect("leaf active split");
    active.node_id = Some("leaf-node".into());
    root_storage
        .upsert_shared_index_catalog("leaf-node", &catalog)
        .await
        .expect("shared leaf catalog");

    let mut leaf_config = AppConfig::from_env();
    leaf_config.bot_endpoints.clear();
    leaf_config.database_url = None;
    leaf_config.admin_api_token = "leaf-token".into();
    leaf_config.leaf_api_token = "leaf-token".into();
    let crawler = ThreeChannelCrawler::new(&leaf_config, { let __idx: Arc<dyn sousou_core::IndexPort> = leaf_engine.clone(); __idx }).await;
    let app = build_admin_router(AdminState {
        config: leaf_config,
        engine: leaf_engine.clone(),
        crawler,
        payment: None,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind leaf");
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let base = format!("http://{addr}");
    let peer = RemoteLeafPeer {
        node_id: "leaf-node".into(),
        base_url: base.clone(),
    };
    let remote: Arc<dyn RemoteLeafClient> =
        Arc::new(HttpRemoteLeafClient::new(std::slice::from_ref(&peer), "leaf-token"));
    let root_engine = SearchEngine::new_in_memory_with_remote_leaf(root_storage, Some(remote))
        .await
        .expect("root engine");

    let resp = root_engine
        .search(SearchRequest {
            raw_query: "remoteleafneedle".into(),
            page_size: 5,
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
    assert!(
        ids.contains(&"msg:-9901:1"),
        "root must receive the hit from real HTTP remote leaf: {ids:?}"
    );

    // 未带 leaf token 时拒绝；generation 落后于请求时返回冲突（root 会 fail-open）。
    let cold_call = RemoteLeafCall {
        leaf: RemoteLeafRequest {
            split_id: "sousou_lexical:00000001".into(),
            index_name: LEXICAL_INDEX_NAME.into(),
            node_id: "leaf-node".into(),
            uri: "ram://sousou_lexical".into(),
            generation: 999,
            snapshot_generation: 999,
        },
        query: HydratedQuery::default(),
        request: SearchRequest::default(),
        limit: 5,
    };
    let client = reqwest::Client::new();
    let url = format!("{base}/api/index/leaf/retrieve");
    let unauthorized = client
        .post(&url)
        .json(&cold_call)
        .send()
        .await
        .expect("unauthorized leaf call");
    assert_eq!(unauthorized.status().as_u16(), 401);
    let conflict = client
        .post(&url)
        .header("x-leaf-token", "leaf-token")
        .json(&cold_call)
        .send()
        .await
        .expect("stale generation leaf call");
    assert_eq!(conflict.status().as_u16(), 409);
}