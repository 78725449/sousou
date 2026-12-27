//! B07：发布锁、catalog 世代、原子 checkpoint 与 time-to-search 的端到端验证。
use chrono::{Duration, Utc};
use sousou_core::*;
use sousou_index::SearchEngine;
use sousou_storage::MemoryStorage;
use std::sync::Arc;

fn doc(peer_id: i64, msg: i64, body: &str, arrival: chrono::DateTime<Utc>) -> IndexedDocument {
    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{msg}"),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: Some("publish_metric_chan".into()),
        peer_title: "Publish Metric".into(),
        message_id: Some(msg),
        url: format!("https://t.me/publish_metric_chan/{msg}"),
        title: body.chars().take(40).collect(),
        body: body.into(),
        media_codes: vec![],
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: "F".into(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: 100,
        forwards: 1,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: Utc::now(),
        indexed_at: arrival,
    }
}

#[tokio::test]
async fn publish_with_checkpoint_records_stage_metrics_and_generation() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let arrival = Utc::now() - Duration::milliseconds(1500);
    let docs = vec![
        doc(-8101, 1, "publishmetric alpha searchable body", arrival),
        doc(-8102, 2, "publishmetric beta searchable body", arrival),
        doc(
            -8103,
            3,
            "澳门娱乐城 百家乐 真人视讯 首存送彩金 返水 publishmetric",
            arrival,
        ),
    ];
    let checkpoint = CrawlCheckpoint {
        subject_key: "@publishmetric".into(),
        newest_cursor: 321,
        oldest_cursor: 12,
        pending_gaps: Vec::new(),
        updated_at: None,
    };
    let outcome = engine
        .publish_documents_with_checkpoint(docs, Some(&checkpoint), "node-test", None)
        .await
        .unwrap();
    assert_eq!(outcome.stored, 3, "all rows stored in the data plane");
    assert_eq!(outcome.searchable, 2, "only benign rows are searchable");
    assert_eq!(outcome.hidden, 1, "gambling row stored hidden with gate reason");
    assert!(outcome.generation > 0, "catalog generation returned with publish");
    assert!(
        outcome.max_time_to_search_ms.is_some_and(|ms| ms >= 1000),
        "arrival timestamp must drive time-to-search: {:?}",
        outcome.max_time_to_search_ms
    );

    let saved = storage
        .get_crawl_checkpoint("@publishmetric")
        .await
        .unwrap()
        .expect("checkpoint committed with publish");
    assert_eq!((saved.newest_cursor, saved.oldest_cursor), (321, 12));

    let metrics = storage.get_metrics().await.unwrap();
    assert_eq!(metrics.ingest.docs_searchable, 2);
    assert!(metrics.ingest.docs_hidden >= 1);
    assert!(metrics.ingest.time_to_search_count >= 2);
    assert!(metrics.ingest.time_to_search_max_ms >= 1000);
    assert_eq!(metrics.ingest.last_generation, outcome.generation);
    assert!(metrics.ingest.last_publish_at.is_some());
    assert!(
        metrics.ingest.recent_publishes.iter().any(|r| {
            r.status == "published"
                && r.generation == outcome.generation
                && r.checkpoint_key.as_deref() == Some("@publishmetric")
                && r.searchable_docs == 2
        }),
        "publish run summary must expose generation/checkpoint/counts"
    );
    assert!(metrics.active_publish_lock.is_none(), "lock released after publish");

    let shared = storage
        .list_shared_index_splits(LEXICAL_INDEX_NAME)
        .await
        .unwrap();
    let active = shared
        .iter()
        .find(|s| s.generation == outcome.generation)
        .expect("published split must be visible in shared catalog");
    assert!(active.tags.iter().any(|t| t == "post"));
    assert!(active.time_range.is_some(), "split metadata must carry time range");
    assert!(active.node_id.is_some(), "split metadata must carry owner node");

    let resp = engine
        .search(SearchRequest {
            raw_query: "publishmetric".into(),
            page_size: 10,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .unwrap();
    let ids: Vec<&str> = resp.hits.iter().map(|h| h.document.doc_id.as_str()).collect();
    assert!(ids.contains(&"msg:-8101:1"), "{ids:?}");
    assert!(ids.contains(&"msg:-8102:2"), "{ids:?}");
    assert!(
        !ids.iter().any(|id| id.contains("-8103")),
        "gate-hidden document must not enter search: {ids:?}"
    );

    // 隐藏 / 恢复同步共享 catalog（新世代），搜索立即跟随检索面变化。
    let generation_before_hide = active.generation;
    engine
        .set_peer_visibility(-8101, PEER_STATUS_HIDDEN)
        .await
        .unwrap();
    let after_hide = storage
        .list_shared_index_splits(LEXICAL_INDEX_NAME)
        .await
        .unwrap();
    assert!(
        after_hide
            .iter()
            .any(|s| s.generation > generation_before_hide),
        "hide must publish a new shared catalog generation"
    );
    let resp_hidden = engine
        .search(SearchRequest {
            raw_query: "publishmetric".into(),
            page_size: 10,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(!resp_hidden
        .hits
        .iter()
        .any(|h| h.document.doc_id == "msg:-8101:1"));

    engine
        .set_peer_visibility(-8101, PEER_STATUS_INDEXED)
        .await
        .unwrap();
    let resp_restored = engine
        .search(SearchRequest {
            raw_query: "publishmetric".into(),
            page_size: 10,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(resp_restored
        .hits
        .iter()
        .any(|h| h.document.doc_id == "msg:-8101:1"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_publish_batches_are_serialized_with_distinct_generations() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let arrival = Utc::now() - Duration::milliseconds(150);
    let e1 = engine.clone();
    let e2 = engine.clone();
    let cp1 = CrawlCheckpoint {
        subject_key: "@concurrent-a".into(),
        newest_cursor: 10,
        oldest_cursor: 0,
        pending_gaps: Vec::new(),
        updated_at: None,
    };
    let cp2 = CrawlCheckpoint {
        subject_key: "@concurrent-b".into(),
        newest_cursor: 20,
        oldest_cursor: 0,
        pending_gaps: Vec::new(),
        updated_at: None,
    };
    let h1 = tokio::spawn(async move {
        e1.publish_documents_with_checkpoint(
            vec![doc(-8201, 1, "concurrentpublish alpha", arrival)],
            Some(&cp1),
            "node-a",
            None,
        )
        .await
        .unwrap()
    });
    let h2 = tokio::spawn(async move {
        e2.publish_documents_with_checkpoint(
            vec![doc(-8202, 2, "concurrentpublish beta", arrival)],
            Some(&cp2),
            "node-b",
            None,
        )
        .await
        .unwrap()
    });
    let (o1, o2) = tokio::join!(h1, h2);
    let o1 = o1.unwrap();
    let o2 = o2.unwrap();
    assert!(o1.generation > 0 && o2.generation > 0);
    assert_ne!(
        o1.generation, o2.generation,
        "publish lock must serialize commits into distinct catalog generations"
    );
    assert!(storage.get_crawl_checkpoint("@concurrent-a").await.unwrap().is_some());
    assert!(storage.get_crawl_checkpoint("@concurrent-b").await.unwrap().is_some());
    let metrics = storage.get_metrics().await.unwrap();
    assert!(metrics.ingest.batches >= 2);
    assert!(metrics.ingest.docs_searchable >= 2);
    assert!(
        metrics.active_publish_lock.is_none(),
        "both publishes must release the shared lock"
    );

    let resp = engine
        .search(SearchRequest {
            raw_query: "concurrentpublish".into(),
            page_size: 10,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .unwrap();
    let ids: Vec<&str> = resp.hits.iter().map(|h| h.document.doc_id.as_str()).collect();
    assert!(ids.contains(&"msg:-8201:1"), "{ids:?}");
    assert!(ids.contains(&"msg:-8202:2"), "{ids:?}");
}
