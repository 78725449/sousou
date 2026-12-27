//! RI-05：DB 主体级文档统计（Memory 必跑；配置测试库时同断言跑 PostgreSQL）。

use chrono::{DateTime, Utc};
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
        username: Some(format!("ri05_{}", id.unsigned_abs())),
        invite_hash: None,
        peer_type: "channel".into(),
        title: format!("RI05 peer {id}"),
        about: "ri05 storage fixture".into(),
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
    message_id: Option<i64>,
    published_at: DateTime<Utc>,
    status: &str,
) -> IndexedDocument {
    IndexedDocument {
        doc_id: doc_id.into(),
        doc_kind: kind,
        peer_id,
        peer_username: Some(format!("ri05_{}", peer_id.unsigned_abs())),
        peer_title: format!("RI05 peer {peer_id}"),
        message_id,
        url: format!("https://t.me/ri05/{doc_id}"),
        title: format!("doc {doc_id}"),
        body: "ri05 body long enough for indexed document fixture tests".into(),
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
async fn peer_document_stats_counts_visibility_and_latest_content() {
    for (name, store) in backends().await {
        let seed = nonce();
        let peer_a = -(700_000_000 + seed);
        let peer_b = peer_a - 10_000_000;
        store.upsert_peer(&peer_fixture(peer_a)).await.unwrap();
        store.upsert_peer(&peer_fixture(peer_b)).await.unwrap();

        let prefix = format!("ri05-{seed}");
        let card = doc_fixture(
            &format!("{prefix}:card"),
            peer_a,
            DocKind::Channel,
            None,
            at(1_760_000_600),
            PEER_STATUS_INDEXED,
        );
        let post1 = doc_fixture(
            &format!("{prefix}:p1"),
            peer_a,
            DocKind::Post,
            Some(1),
            at(1_760_000_100),
            PEER_STATUS_INDEXED,
        );
        let post2 = doc_fixture(
            &format!("{prefix}:p2"),
            peer_a,
            DocKind::Post,
            Some(2),
            at(1_760_000_200),
            PEER_STATUS_INDEXED,
        );
        let hidden = doc_fixture(
            &format!("{prefix}:h"),
            peer_a,
            DocKind::Video,
            Some(3),
            at(1_760_000_400),
            PEER_STATUS_HIDDEN,
        );
        let only_hidden = doc_fixture(
            &format!("{prefix}:b-h"),
            peer_b,
            DocKind::Post,
            Some(9),
            at(1_760_000_500),
            PEER_STATUS_HIDDEN,
        );
        for d in [&card, &post1, &post2, &hidden, &only_hidden] {
            store.upsert_document(d).await.unwrap();
        }

        let all = store.peer_document_stats(None).await.unwrap();
        let a = all.get(&peer_a).unwrap_or_else(|| panic!("[{name}] missing peer_a"));
        assert_eq!(a.indexed_docs, 3, "[{name}] card + 2 indexed posts");
        assert_eq!(a.hidden_docs, 1, "[{name}] hidden row retained in DB");
        assert_eq!(a.latest_post_at, Some(at(1_760_000_200)), "[{name}] card excluded from latest post");
        assert_eq!(a.latest_message_id, Some(2), "[{name}] latest message id");

        let b = all.get(&peer_b).unwrap_or_else(|| panic!("[{name}] missing peer_b"));
        assert_eq!(b.indexed_docs, 0);
        assert_eq!(b.hidden_docs, 1);
        assert_eq!(b.latest_post_at, None);

        let only_a = store.peer_document_stats(Some(&[peer_a])).await.unwrap();
        assert_eq!(only_a.len(), 1, "[{name}] peer filter");
        assert!(only_a.contains_key(&peer_a));
        assert!(store.peer_document_stats(Some(&[])).await.unwrap().is_empty());
    }
}
// ---------------------------------------------------------------------------
// C-3：消息 reaction 计数（`set_document_reactions` / `add_document_reactions`）
// ---------------------------------------------------------------------------

/// 绝对值写入（匿名计数）与增量累加（单用户增删）双后端一致；未收录文档返回 false 不建行；
/// 重抓（upsert）不会把已有 reaction 计数重置为 0。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn document_reactions_set_add_and_survive_reupsert() {
    for (name, store) in backends().await {
        let peer_id = -(nonce() + 1);
        let doc_id = format!("msg:{peer_id}:1001");
        let peer = peer_fixture(peer_id);
        store.upsert_peer(&peer).await.unwrap();
        let mut doc = doc_fixture(&doc_id, peer_id, DocKind::Post, Some(1001), at(1_760_000_100), "indexed");
        doc.reactions = 0;
        store.upsert_document(&doc).await.unwrap();

        // 绝对值：匿名计数事件给的是总数。
        assert!(store.set_document_reactions(&doc_id, 7).await.unwrap(), "[{name}] doc exists");
        assert_eq!(
            store.get_document(&doc_id).await.unwrap().unwrap().reactions,
            7,
            "[{name}] absolute total stored"
        );

        // 增量：普通 reaction 事件的单用户增删。
        assert!(store.add_document_reactions(&doc_id, 2).await.unwrap());
        assert_eq!(
            store.get_document(&doc_id).await.unwrap().unwrap().reactions,
            9,
            "[{name}] delta applied"
        );
        // 下限 0：负数 delta 不会把计数压成负值。
        assert!(store.add_document_reactions(&doc_id, -50).await.unwrap());
        assert_eq!(
            store.get_document(&doc_id).await.unwrap().unwrap().reactions,
            0,
            "[{name}] clamped at zero"
        );

        // 重抓：upsert 走 DO UPDATE 不清 reactions（否则每次重抓都会把计数清零）。
        assert!(store.set_document_reactions(&doc_id, 5).await.unwrap());
        let mut refetched = doc.clone();
        refetched.title = "refetched title".into();
        store.upsert_document(&refetched).await.unwrap();
        let after = store.get_document(&doc_id).await.unwrap().unwrap();
        assert_eq!(after.reactions, 5, "[{name}] upsert preserves reactions");
        assert_eq!(after.title, "refetched title", "[{name}] upsert still updates title");

        // 未收录的消息：不建新行，返回 false。
        assert!(!store.set_document_reactions("msg:-1:999999", 3).await.unwrap());
        assert!(!store.add_document_reactions("msg:-1:999999", 1).await.unwrap());
        assert!(store.get_document("msg:-1:999999").await.unwrap().is_none());
    }
}
