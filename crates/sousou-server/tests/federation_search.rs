//! P3 merge: ads -> own results -> deduped federated snapshot, one flat paginated list.

use sousou_core::*;
use sousou_index::SearchEngine;
use sousou_storage::MemoryStorage;
use std::sync::Arc;

fn fed(username: &str, title: &str, kind: &str, members: i32) -> FederatedItem {
    FederatedItem {
        id: 0,
        snapshot_id: 0,
        position: 0,
        username: username.to_string(),
        title: title.to_string(),
        member_count: members,
        kind: kind.to_string(),
        state: "federated".to_string(),
    }
}

fn own_peer() -> TgPeer {
    TgPeer {
        id: 4242,
        username: Some("own_chan".into()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: "自家频道 星际穿越".into(),
        about: "星际穿越 深度解析与影评".into(),
        member_count: 500,
        online_count: 0,
        avg_views: 0.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.2,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw: false,
        simhash: 0,
        status: "active".into(),
        tier: "E".to_string(),
        tier_since: Some(chrono::Utc::now()),
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: chrono::Utc::now(),
    }
}

#[tokio::test]
async fn federated_items_append_after_own_and_dedupe_in_one_flat_list() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    engine.ingest_peer(own_peer()).await.unwrap();

    storage
        .save_keyword_snapshot(
            "星际穿越",
            "aggregate",
            &[
                fed("gamma_chan", "Gamma 星际穿越", "channel", 900),
                fed("own_chan", "Own 副本（应被去重）", "channel", 100),
                fed("delta_group", "Delta 讨论组", "group", 40),
                fed("gamma_chan", "Gamma 重复条目", "channel", 900),
            ],
            3600,
        )
        .await
        .unwrap();

    // 1) Default search returns own first, then deduped snapshot items in snapshot order.
    let resp = engine
        .search(SearchRequest {
            raw_query: "星际穿越".into(),
            page: 1,
            page_size: 12,
            ..Default::default()
        })
        .await
        .unwrap();
    let names: Vec<Option<String>> = resp.hits.iter().map(|h| h.document.peer_username.clone()).collect();
    assert_eq!(
        names,
        vec![
            Some("own_chan".into()),
            Some("gamma_chan".into()),
            Some("delta_group".into()),
        ]
    );
    assert!(resp.hits[0].document.doc_id.starts_with("peer:"));
    assert!(resp.hits[1].document.doc_id.starts_with("fed:"));
    assert_eq!(resp.hits[1].document.peer_id, 0);
    assert_eq!(resp.hits[1].peer_member_count, 900);
    assert!(!resp.has_next_page);

    // 2) Flat pagination slices the merged stream as a whole (no own/federated boundary).
    let page1 = engine
        .search(SearchRequest { raw_query: "星际穿越".into(), page: 1, page_size: 2, ..Default::default() })
        .await
        .unwrap();
    let page2 = engine
        .search(SearchRequest { raw_query: "星际穿越".into(), page: 2, page_size: 2, ..Default::default() })
        .await
        .unwrap();
    assert_eq!(page1.hits.len(), 2);
    assert!(page1.has_next_page);
    assert_eq!(page2.hits.len(), 1);
    assert_eq!(page2.hits[0].document.peer_username.as_deref(), Some("delta_group"));

    // 3) `content` branch / kind facet never includes aggregate peer cards.
    let content = engine
        .search(SearchRequest {
            raw_query: "星际穿越".into(),
            branch_filter: Some("content".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(content.hits.is_empty());

    // 4) `group` branch keeps only the group aggregate item.
    let groups = engine
        .search(SearchRequest {
            raw_query: "星际穿越".into(),
            branch_filter: Some("group".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(groups.hits.len(), 1);
    assert_eq!(groups.hits[0].document.peer_username.as_deref(), Some("delta_group"));

    // 5) No snapshot -> own-only results, unchanged.
    let none = engine
        .search(SearchRequest { raw_query: "完全没有快照的词".into(), ..Default::default() })
        .await
        .unwrap();
    assert!(none.hits.is_empty());
}


fn peer(id: i64, username: &str, peer_type: &str, title: &str, about: &str) -> TgPeer {
    TgPeer {
        id,
        username: Some(username.into()),
        invite_hash: None,
        peer_type: peer_type.into(),
        title: title.into(),
        about: about.into(),
        member_count: 300,
        online_count: 0,
        avg_views: 0.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.2,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw: false,
        simhash: 0,
        status: "active".into(),
        tier: "E".to_string(),
        tier_since: Some(chrono::Utc::now()),
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: chrono::Utc::now(),
    }
}

#[tokio::test]
async fn bot_kind_filter_and_minor_filter_toggle() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    engine
        .ingest_peer(peer(5555, "helper_bot", "bot", "检索机器人助手", "机器人 助手 工具"))
        .await
        .unwrap();
    engine
        .ingest_peer(peer(6666, "tutor_chan", "channel", "补习资讯频道", "15岁 高中生 补习 资料"))
        .await
        .unwrap();

    // 机器人 category = facets["kind"] = "bot" → only the bot peer card.
    let bots = engine
        .search(SearchRequest {
            raw_query: "机器人".into(),
            facets: [("kind".to_string(), "bot".to_string())].into_iter().collect(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(bots.hits.len(), 1);
    assert_eq!(bots.hits[0].document.doc_kind, DocKind::Bot);
    assert_eq!(bots.hits[0].document.peer_username.as_deref(), Some("helper_bot"));

    // Same query under 频道 excludes the bot.
    let chans = engine
        .search(SearchRequest {
            raw_query: "机器人".into(),
            facets: [("kind".to_string(), "channel".to_string())].into_iter().collect(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(chans.hits.iter().all(|h| h.document.doc_kind != DocKind::Bot));

    // 过滤 (minor content) toggle: default shows the 15-year-old study post; filter hides it.
    let unfiltered = engine
        .search(SearchRequest { raw_query: "补习".into(), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(unfiltered.hits.len(), 1);
    let filtered = engine
        .search(SearchRequest {
            raw_query: "补习".into(),
            minor_filter: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(filtered.hits.is_empty());
}
