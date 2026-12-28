use chrono::{TimeZone, Utc};
use sousou_core::*;
use sousou_index::SearchEngine;
use sousou_storage::MemoryStorage;
use std::sync::Arc;

/// 夹具的指标字段（§5.3 T4：`peer` 8 参 → 5；`doc` 8 参 → 5）。
struct PeerMetrics { tgcred: f64, members: i32, quality: f64, nsfw: bool }

fn peer(id: i64, username: &str, title: &str, tier: &str, m: PeerMetrics) -> TgPeer {
    TgPeer {
        id,
        username: Some(username.into()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: title.into(),
        about: String::new(),
        member_count: m.members,
        online_count: 0,
        avg_views: 100.0,
        active_posters_ratio: 0.0,
        tgcred_score: m.tgcred,
        quality_score: m.quality,
        impersonation_risk: false,
        is_nsfw: m.nsfw,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: tier.into(),
        tier_since: Some(Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap()),
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap(),
    }
}

/// 夹具的互动指标（views / forwards / clicks / impressions）。
struct DocStats { views: i32, forwards: i32, clicks: u64, impressions: u64 }

fn doc(peer_id: i64, msg: i64, title: &str, body: &str, s: DocStats) -> IndexedDocument {
    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{msg}"),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: None,
        peer_title: String::new(),
        message_id: Some(msg),
        url: format!("https://t.me/golden/{msg}"),
        title: title.into(),
        body: body.into(),
        media_codes: vec![],
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: "G".into(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: s.views,
        forwards: s.forwards,
        replies: 0,
        reactions: 0,
        impressions: s.impressions,
        clicks: s.clicks,
        simhash: 0,
        published_at: Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap(),
        indexed_at: Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap(),
    }
}

async fn golden_engine() -> Arc<SearchEngine> {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage).await.unwrap();
    let mut weights = RankingWeights::default();
    weights.freshness_weight = 0.0;
    engine.update_weights(weights).await.unwrap();

    engine.ingest_peer(peer(-3101, "gold_d", "黄金频道 D", "D", PeerMetrics { tgcred: 0.70, members: 5000, quality: 0.60, nsfw: false })).await.unwrap();
    engine.ingest_peer(peer(-3102, "gold_f", "黄金频道 F", "F", PeerMetrics { tgcred: 0.50, members: 3000, quality: 0.50, nsfw: false })).await.unwrap();
    engine.ingest_peer(peer(-3103, "gold_g", "黄金频道 G", "G", PeerMetrics { tgcred: 0.30, members: 1000, quality: 0.40, nsfw: true })).await.unwrap();
    engine.ingest_peer(peer(-3104, "gold_e", "黄金频道 E", "E", PeerMetrics { tgcred: 0.60, members: 4000, quality: 0.55, nsfw: false })).await.unwrap();

    engine.ingest_document(doc(-3101, 1, "量子计算入门", "量子计算 入门 教程 完整版 合集", DocStats { views: 1000, forwards: 10, clicks: 5, impressions: 100 })).await.unwrap();
    engine.ingest_document(doc(-3101, 2, "量子计算进阶", "量子计算 进阶 教程 专题", DocStats { views: 200, forwards: 2, clicks: 1, impressions: 50 })).await.unwrap();
    engine.ingest_document(doc(-3102, 1, "量子计算 教程", "量子计算 教程 入门 合集 精选", DocStats { views: 3000, forwards: 30, clicks: 8, impressions: 200 })).await.unwrap();
    engine.ingest_document(doc(-3103, 1, "量子计算 讨论", "量子计算 教程 量子计算 交流", DocStats { views: 100, forwards: 1, clicks: 0, impressions: 10 })).await.unwrap();
    // 与 msg:-3101:1 同文同指纹的跨频道转载：DiversitySelector 应折叠进主结果。
    engine.ingest_document(doc(-3104, 1, "量子计算入门", "量子计算 入门 教程 完整版 合集", DocStats { views: 500, forwards: 5, clicks: 2, impressions: 40 })).await.unwrap();
    engine
}

#[tokio::test]
async fn golden_search_pipeline_full_access_snapshot() {
    let engine = golden_engine().await;
    let resp = engine
        .search(SearchRequest {
            raw_query: "量子计算".into(),
            bot_profile: BotProfileMode::FullAccess,
            explain: true,
            page_size: 4,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(resp.total_candidates, 4);
    assert_eq!((resp.page_number, resp.page_size), (1, 4));
    assert!(!resp.has_next_page);
    assert_eq!(resp.total_pages, 1);
    assert!(resp.next_cursor.is_none());
    assert_eq!(resp.safe_ios_filtered_count, 0);
    let ids: Vec<&str> = resp.hits.iter().map(|h| h.document.doc_id.as_str()).collect();
    assert_eq!(ids, vec!["msg:-3101:2", "msg:-3102:1", "msg:-3101:1", "msg:-3103:1"]);
    let folded: Vec<usize> = resp.hits.iter().map(|h| h.folded_similar_count).collect();
    assert_eq!(folded, vec![0, 0, 1, 0], "同文转载折叠进主结果");
    let rounded = |v: f64| (v * 1_000_000.0).round() / 1_000_000.0;
    let scores: Vec<f64> = resp.hits.iter().map(|h| rounded(h.score)).collect();
    assert_eq!(scores, vec![0.903814, 0.840274, 0.900093, 0.774148]);
    let b = resp.hits[0].breakdown.as_ref().expect("explain breakdown");
    assert_eq!(rounded(b.rrf_base), 0.241935);
    assert_eq!(rounded(b.bm25_component), 0.278920);
    assert_eq!(rounded(b.final_score), rounded(resp.hits[0].score));
    assert_eq!(resp.hits[0].document.doc_id, "msg:-3101:2");
}

#[tokio::test]
async fn golden_search_pipeline_safe_ios_and_next_page() {
    let engine = golden_engine().await;
    let resp = engine
        .search(SearchRequest {
            raw_query: "量子计算".into(),
            bot_profile: BotProfileMode::SafeIos,
            page_size: 2,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        resp.safe_ios_filtered_count, 1,
        "Safe-iOS hides the adult peer"
    );
    assert_eq!(resp.total_candidates, 3);
    assert!(resp.has_next_page);
    assert_eq!(resp.total_pages, 2);
    assert_eq!(resp.page_number, 1);
    assert!(resp.previous_cursor.is_none());
    let page1_ids: Vec<String> = resp
        .hits
        .iter()
        .map(|h| h.document.doc_id.clone())
        .collect();
    assert_eq!(page1_ids, vec!["msg:-3101:2", "msg:-3101:1"]);
    let rounded = |v: f64| (v * 1_000_000.0).round() / 1_000_000.0;
    let scores: Vec<f64> = resp.hits.iter().map(|h| rounded(h.score)).collect();
    assert_eq!(scores, vec![0.924894, 0.920115]);

    let cursor = resp.next_cursor.clone().expect("next cursor");
    assert!(cursor.starts_with("c1-"));
    let page2 = engine
        .search(SearchRequest {
            raw_query: "量子计算".into(),
            bot_profile: BotProfileMode::SafeIos,
            page_size: 2,
            record_search_log: false,
            cursor: Some(cursor),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(page2.page_number, 2);
    assert_eq!(page2.total_pages, 2);
    assert!(!page2.has_next_page);
    assert!(page2.next_cursor.is_none());
    assert!(page2.previous_cursor.is_some());
    assert_eq!(page2.safe_ios_filtered_count, 1);
    assert_eq!(page2.hits.len(), 1);
    assert_eq!(page2.hits[0].document.doc_id, "msg:-3102:1");
    assert!(page2.hits[0].score > 0.0);

    // 上一页游标回到同一个快照的首页，结果顺序完全一致。
    let back = engine
        .search(SearchRequest {
            raw_query: "量子计算".into(),
            bot_profile: BotProfileMode::SafeIos,
            page_size: 2,
            record_search_log: false,
            cursor: page2.previous_cursor.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(back.page_number, 1);
    let back_ids: Vec<String> = back
        .hits
        .iter()
        .map(|h| h.document.doc_id.clone())
        .collect();
    assert_eq!(back_ids, page1_ids);
}
