//! RI-05：主体级索引统计、DB↔索引对账与性能基线（只读，不改变默认 profile/评分）。

use chrono::{DateTime, Utc};
use sousou_core::*;
use sousou_index::{IndexStatsPort, LexicalIndex, SearchEngine, ShardedLexicalIndex, TantivyLexicalIndex};
use sousou_storage::MemoryStorage;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn at(secs: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(secs, 0).expect("timestamp")
}

fn doc(
    doc_id: &str,
    peer_id: i64,
    kind: DocKind,
    message_id: Option<i64>,
    published_at: DateTime<Utc>,
    status: &str,
) -> IndexedDocument {
    IndexedDocument {
        doc_id: doc_id.into(),
        doc_kind: kind,
        peer_id,
        peer_username: Some(format!("peer_{}", peer_id.unsigned_abs())),
        peer_title: format!("Peer {peer_id}"),
        message_id,
        url: format!("https://t.me/peer_{}/{doc_id}", peer_id.unsigned_abs()),
        title: format!("Index stats {doc_id}"),
        body: "normal searchable body with enough content for lexical indexing".into(),
        media_codes: Vec::new(),
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: "F".into(),
        status: status.into(),
        gate_reason: String::new(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at,
        indexed_at: published_at,
    }
}

#[tokio::test]
async fn peer_index_stats_use_fast_fields_and_exclude_hidden_and_cards_from_latest() {
    let idx = TantivyLexicalIndex::open_or_in_ram(None).expect("in-memory index");
    let peer_a = -101;
    let peer_b = -100;
    idx.upsert_documents(&[
        doc("a:p1", peer_a, DocKind::Post, Some(1), at(1_760_000_100), PEER_STATUS_INDEXED),
        doc("a:p2", peer_a, DocKind::Post, Some(2), at(1_760_000_200), PEER_STATUS_INDEXED),
        doc("a:hidden", peer_a, DocKind::Post, Some(3), at(1_760_000_300), PEER_STATUS_HIDDEN),
        doc("a:card", peer_a, DocKind::Channel, None, at(1_760_000_400), PEER_STATUS_INDEXED),
        doc("b:p1", peer_b, DocKind::Post, Some(7), at(1_760_000_150), PEER_STATUS_INDEXED),
    ])
    .unwrap();

    let stats = idx
        .peer_index_stats(Some(&[peer_a, peer_b, -999]))
        .await
        .unwrap();
    assert_eq!(stats.len(), 3);
    let a = stats.iter().find(|s| s.peer_id == peer_a).unwrap();
    assert_eq!(a.indexed_docs, 3, "2 indexed posts + card; hidden doc not counted");
    assert_eq!(a.latest_post_at, Some(at(1_760_000_200)), "newer card/hidden doc ignored");
    assert_eq!(a.latest_message_id, Some(2));
    let b = stats.iter().find(|s| s.peer_id == peer_b).unwrap();
    assert_eq!(b.indexed_docs, 1);
    assert_eq!(b.latest_message_id, Some(7));
    let missing = stats.iter().find(|s| s.peer_id == -999).unwrap();
    assert_eq!(missing.indexed_docs, 0);
    assert_eq!(missing.latest_post_at, None);

    let all = idx.peer_index_stats(None).await.unwrap();
    assert_eq!(all.iter().map(|s| s.peer_id).collect::<Vec<_>>(), vec![peer_a, peer_b]);
}

#[tokio::test]
async fn reconcile_reports_missing_extra_latest_and_recovers_after_rebuild() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let peer_id = -4242;
    let doc1 = doc("ri05:1", peer_id, DocKind::Post, Some(1), at(1_760_000_100), PEER_STATUS_INDEXED);
    let doc2 = doc("ri05:2", peer_id, DocKind::Post, Some(2), at(1_760_000_200), PEER_STATUS_INDEXED);
    engine.ingest_document(doc1.clone()).await.unwrap();
    engine.ingest_document(doc2.clone()).await.unwrap();

    let report = engine.reconcile_peer_index(Some(&[peer_id])).await.unwrap();
    assert_eq!(report.drift_peers, 0, "{report:?}");
    assert_eq!(report.db_indexed_docs, 2);
    assert_eq!(report.index_indexed_docs, 2);
    assert_eq!(report.items[0].status, IndexReconcileStatus::Ok);
    assert_eq!(report.items[0].db_latest_message_id, Some(2));
    assert_eq!(report.items[0].index_latest_message_id, Some(2));

    // 真实隐藏链路：DB status=hidden + 索引移出可检索集合 -> 对账仍一致。
    storage
        .set_document_status(&doc1.doc_id, PEER_STATUS_HIDDEN)
        .await
        .unwrap();
    engine
        .lexical
        .remove_documents(&[doc1.doc_id.clone()])
        .await
        .unwrap();
    let hidden = engine.reconcile_peer_index(Some(&[peer_id])).await.unwrap();
    assert_eq!(hidden.items[0].status, IndexReconcileStatus::Ok, "{hidden:?}");
    assert_eq!(hidden.db_indexed_docs, 1);
    assert_eq!(hidden.index_indexed_docs, 1);
    assert_eq!(hidden.items[0].db_hidden_docs, 1);

    // 仅从索引移除（DB 仍 indexed）-> 发现缺失漂移。
    engine
        .lexical
        .remove_documents(&[doc2.doc_id.clone()])
        .await
        .unwrap();
    let missing = engine.reconcile_peer_index(Some(&[peer_id])).await.unwrap();
    assert_eq!(missing.items[0].status, IndexReconcileStatus::MissingInIndex, "{missing:?}");
    assert_eq!(missing.index_delta, -1);

    // 从 DB 重建 -> 隐藏行不复活，仍 indexed 的行回到索引 -> 一致。
    engine.rebuild_lexical_from_storage().await.unwrap();
    let rebuilt = engine.reconcile_peer_index(Some(&[peer_id])).await.unwrap();
    assert_eq!(rebuilt.items[0].status, IndexReconcileStatus::Ok, "{rebuilt:?}");
    assert_eq!(rebuilt.index_indexed_docs, 1);

    // 仅往索引塞一条记录（DB 无对应行）-> 发现多余漂移。
    let extra = doc("ri05:extra", peer_id, DocKind::Post, Some(99), at(1_760_000_500), PEER_STATUS_INDEXED);
    engine.lexical.upsert_documents(&[extra.clone()]).await.unwrap();
    let extra_report = engine.reconcile_peer_index(Some(&[peer_id])).await.unwrap();
    assert_eq!(extra_report.items[0].status, IndexReconcileStatus::ExtraInIndex, "{extra_report:?}");
    assert_eq!(extra_report.index_delta, 1);
    engine
        .lexical
        .remove_documents(&[extra.doc_id])
        .await
        .unwrap();
    let fixed = engine.reconcile_peer_index(Some(&[peer_id])).await.unwrap();
    assert_eq!(fixed.items[0].status, IndexReconcileStatus::Ok, "{fixed:?}");
}

#[tokio::test]
async fn sharded_index_stats_merge_counts_and_latest_across_shards() {
    let idx = ShardedLexicalIndex::open(None, 2).expect("in-memory shards");
    let peer_id = -202;
    let docs: Vec<IndexedDocument> = (1..=10)
        .map(|i| {
            doc(
                &format!("shard:{i}"),
                peer_id,
                DocKind::Post,
                Some(i),
                at(1_760_000_000 + i),
                PEER_STATUS_INDEXED,
            )
        })
        .collect();
    idx.upsert_documents(&docs).await.unwrap();
    let stats = idx.peer_index_stats(Some(&[peer_id])).await.unwrap();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].indexed_docs, 10);
    assert_eq!(stats[0].latest_post_at, Some(at(1_760_000_010)));
    assert_eq!(stats[0].latest_message_id, Some(10));
}

#[tokio::test]
async fn index_stats_baseline_uses_term_dictionary_and_fast_field_without_full_stored_scan() {
    let idx = TantivyLexicalIndex::open_or_in_ram(None).expect("in-memory index");
    let docs: Vec<IndexedDocument> = (0..2_000)
        .map(|i| {
            let peer_id = -1_000 - (i % 20);
            doc(
                &format!("bench:{i}"),
                peer_id,
                DocKind::Post,
                Some(i as i64 + 1),
                at(1_760_000_000 + i as i64),
                PEER_STATUS_INDEXED,
            )
        })
        .collect();
    idx.upsert_documents(&docs).unwrap();
    let _ = idx.peer_index_stats(Some(&[-1_000])).await.unwrap();
    let started = Instant::now();
    let stats = idx.peer_index_stats(None).await.unwrap();
    let elapsed = started.elapsed();
    assert_eq!(stats.len(), 20);
    assert_eq!(stats.iter().map(|s| s.indexed_docs).sum::<u64>(), 2_000);
    assert!(
        elapsed < Duration::from_secs(5),
        "fast-field stats baseline too slow: {elapsed:?}"
    );
    eprintln!(
        "RI-05 index stats baseline: 2000 docs / 20 peers, all-peer stats {:.3} ms",
        elapsed.as_secs_f64() * 1000.0
    );
}