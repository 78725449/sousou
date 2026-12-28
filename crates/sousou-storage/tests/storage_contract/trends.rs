//! RI-06：需求侧/供给侧趋势原始聚合（Memory 必跑；配置测试库时同断言跑 PostgreSQL）。

use chrono::{DateTime, Duration, Utc};
use sousou_core::*;
use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = Arc<dyn StorageRepository>;

async fn backends() -> Vec<(&'static str, Store)> {
    let mut out: Vec<(&'static str, Store)> = vec![("memory", Arc::new(MemoryStorage::new()))];
    if let (Ok(db), Ok(redis)) = (std::env::var("TEST_DATABASE_URL"), std::env::var("TEST_REDIS_URL")) {
        out.push((
            "postgres",
            Arc::new(
                PostgresRedisStorage::connect(&db, &redis)
                    .await
                    .expect("TEST_DATABASE_URL/TEST_REDIS_URL set but connection failed"),
            ),
        ));
    }
    out
}

fn nonce() -> i64 {
    (SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() % 100_000_000) as i64
}

fn at(secs: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(secs, 0).expect("timestamp")
}

fn peer_fixture(id: i64) -> TgPeer {
    TgPeer {
        id,
        username: Some(format!("ri06_{}", id.unsigned_abs())),
        invite_hash: None,
        peer_type: "channel".into(),
        title: format!("RI06 peer {id}"),
        about: "ri06 trend fixture".into(),
        member_count: 10,
        online_count: 1,
        avg_views: 1.0,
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
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: at(1_760_000_000),
    }
}

fn doc_fixture(
    doc_id: &str,
    peer_id: i64,
    kind: DocKind,
    title: &str,
    body: &str,
    published_at: DateTime<Utc>,
    status: &str,
) -> IndexedDocument {
    IndexedDocument {
        doc_id: doc_id.into(),
        doc_kind: kind,
        peer_id,
        peer_username: Some(format!("ri06_{}", peer_id.unsigned_abs())),
        peer_title: format!("RI06 peer {peer_id}"),
        message_id: Some(1),
        url: format!("https://t.me/ri06/{doc_id}"),
        title: title.into(),
        body: body.into(),
        media_codes: Vec::new(),
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: "E".into(),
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
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trend_queries_use_true_window_denominators_for_demand_and_supply() {
    for (name, store) in backends().await {
        let now = Utc::now();
        let search_from = now - Duration::minutes(5);
        let search_to = now + Duration::minutes(5);
        // 共享 PG 库上其它测试也会写 search_logs（同一 5 分钟窗口），所以本测试的关键词
        // 带唯一 nonce 后缀，只统计自己这 5 条，不做全表断言。
        let seed = nonce();
        let t_zhongzi = format!("中字{seed}");
        let t_zimu = format!("中文字幕{seed}");
        let t_hd = format!("高清{seed}");
        let t_other = format!("无关词{seed}");
        for (query, result_count) in [
            (t_zhongzi.as_str(), 0usize),
            (t_zimu.as_str(), 2),
            (t_zimu.as_str(), 1),
            (t_hd.as_str(), 0),
            (t_other.as_str(), 1),
        ] {
            store
                .record_search_log(&SearchLogRecord { tg_user_id: None, source_group_id: None, bot_username: "ri06bot", query: query, category: "test", result_count: result_count, latency_ms: 0, chat_type: "private" })
                .await
                .unwrap();
        }
        let rows = store.search_term_counts(search_from, search_to).await.unwrap();
        let lookup = |term: &str| {
            rows.iter()
                .find(|r| r.term == term)
                .unwrap_or_else(|| panic!("[{name}] missing term {term}: {rows:?}"))
        };
        assert_eq!((lookup(&t_zhongzi).searches, lookup(&t_zhongzi).zero_results), (1, 1), "[{name}]");
        assert_eq!(
            (lookup(&t_zimu).searches, lookup(&t_zimu).zero_results),
            (2, 0),
            "[{name}]"
        );
        assert_eq!((lookup(&t_hd).searches, lookup(&t_hd).zero_results), (1, 1), "[{name}]");
        let mine: u64 = rows
            .iter()
            .filter(|r| r.term.ends_with(&seed.to_string()))
            .map(|r| r.searches)
            .sum();
        assert_eq!(mine, 5, "[{name}] only this test's terms count");
        let future = store
            .search_term_counts(now + Duration::hours(1), now + Duration::hours(2))
            .await
            .unwrap();
        assert!(future.is_empty(), "[{name}] window boundary must be [from, to): {future:?}");

        let seed = nonce();
        let peer_a = -(800_000_000 + seed);
        let peer_b = peer_a - 10_000_000;
        store.upsert_peer(&peer_fixture(peer_a)).await.unwrap();
        store.upsert_peer(&peer_fixture(peer_b)).await.unwrap();
        let base = 1_760_000_000i64;
        let docs = [
            doc_fixture(&format!("ri06-{seed}:1"), peer_a, DocKind::Post, "中文字幕 高清 视频", "内容", at(base + 10), PEER_STATUS_INDEXED),
            doc_fixture(&format!("ri06-{seed}:2"), peer_a, DocKind::Post, "普通内容", "这里有中字资源", at(base + 20), PEER_STATUS_INDEXED),
            doc_fixture(&format!("ri06-{seed}:3"), peer_b, DocKind::Post, "无关内容", "普通聊天", at(base + 30), PEER_STATUS_INDEXED),
            doc_fixture(&format!("ri06-{seed}:card"), peer_b, DocKind::Channel, "高清频道", "卡片不属于内容供给", at(base + 40), PEER_STATUS_INDEXED),
            doc_fixture(&format!("ri06-{seed}:hidden"), peer_b, DocKind::Video, "高清中字", "隐藏内容", at(base + 50), PEER_STATUS_HIDDEN),
            doc_fixture(&format!("ri06-{seed}:outside"), peer_a, DocKind::Post, "高清", "窗口外", at(base + 150), PEER_STATUS_INDEXED),
        ];
        for doc in &docs {
            store.upsert_document(doc).await.unwrap();
        }
        let groups = vec![
            ContentTermGroupQuery {
                group_id: "subtitle_zh".into(),
                terms: vec!["中字".into(), "中文字幕".into()],
            },
            ContentTermGroupQuery {
                group_id: "video_hd".into(),
                terms: vec!["高清".into()],
            },
        ];
        let counts = store
            .content_term_counts(at(base), at(base + 100), &groups)
            .await
            .unwrap();
        assert_eq!(counts.total_docs, 3, "[{name}] indexed non-card docs in window");
        assert_eq!(counts.total_peers, 2, "[{name}] distinct publishers in window");
        let subtitle = counts
            .groups
            .iter()
            .find(|g| g.group_id == "subtitle_zh")
            .unwrap();
        assert_eq!((subtitle.matched_docs, subtitle.matched_peers), (2, 1), "[{name}]");
        let hd = counts
            .groups
            .iter()
            .find(|g| g.group_id == "video_hd")
            .unwrap();
        assert_eq!((hd.matched_docs, hd.matched_peers), (1, 1), "[{name}]");
        let empty = store
            .content_term_counts(at(base + 500), at(base + 600), &groups)
            .await
            .unwrap();
        assert_eq!(empty.total_docs, 0, "[{name}]");
        assert_eq!(empty.total_peers, 0, "[{name}]");
    }
}