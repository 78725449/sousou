use sousou_core::*;
use sousou_storage::MemoryStorage;
use std::sync::Arc;

#[tokio::test]
async fn preferences_sessions_and_read_time_profile_roundtrip() {
    let storage = Arc::new(MemoryStorage::new());

    // 显式偏好：可编辑、归一化、可清空
    let saved = storage
        .upsert_user_preference(&UserPreference {
            tg_user_id: 7001,
            city: " 上海 ".into(),
            domains: vec![" AI ".into(), "ai".into()],
            content_types: vec!["Video".into(), "video".into()],
            languages: vec!["ZH".into(), "en".into()],
            digest_subscribed: true,
            notifications_enabled: true,
            updated_at: None,
        })
        .await
        .unwrap();
    assert_eq!(saved.city, "上海");
    assert_eq!(saved.domains, vec!["ai"]);
    assert_eq!(saved.content_types, vec!["video"]);
    assert_eq!(saved.languages, vec!["zh", "en"]);
    assert!(saved.digest_subscribed);
    assert!(saved.notifications_enabled);
    let got = storage.get_user_preference(7001).await.unwrap().expect("preference saved");
    assert_eq!(got.city, "上海");
    storage.clear_user_preference(7001).await.unwrap();
    assert!(storage.get_user_preference(7001).await.unwrap().is_none(), "explicit preference can be cleared");

    // 会话游标：换一批轮次与已看 keys 持久化
    let s1 = storage
        .upsert_user_session(&UserSession {
            tg_user_id: 7001,
            surface: "bot_discovery".into(),
            round: 2,
            seen_keys: vec!["hot_keyword:ai".into(), "entity:peer:-1".into()],
            updated_at: None,
        })
        .await
        .unwrap();
    assert_eq!(s1.round, 2);
    let s2 = storage.get_user_session(7001, "bot_discovery").await.unwrap().expect("session saved");
    assert_eq!(s2.seen_keys.len(), 2);
    assert!(storage.get_user_session(7001, "miniapp_category").await.unwrap().is_none());

    // 行为推断：读时聚合 search_tasks + traffic_events（统一事件流），不建第二份事件库
    let now = chrono::Utc::now();
    storage
        .create_search_task(&SearchTask {
            query_token: "profile-token".into(),
            bot_username: "test_bot".into(),
            chat_id: 7001,
            tg_user_id: Some(7001),
            keyword: "量子计算".into(),
            status: "done".into(),
            created_at: Some(now),
            ..Default::default()
        })
        .await
        .unwrap();
    let doc = IndexedDocument {
        doc_id: "msg:-7001:1".into(),
        doc_kind: DocKind::Video,
        peer_id: -7001,
        peer_username: None,
        peer_title: String::new(),
        message_id: Some(1),
        url: String::new(),
        title: "量子计算".into(),
        body: "量子计算".into(),
        media_codes: vec![],
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: String::new(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: now,
        indexed_at: now,
    };
    storage.upsert_document(&doc).await.unwrap();
    storage
        .record_traffic_events(&[TrafficEvent {
            event_type: TRAFFIC_EVENT_CLICK.to_string(),
            occurred_at: Some(now),
            received_at: Some(now),
            tg_user_id: Some(7001),
            target_kind: "doc".to_string(),
            target_ref: "msg:-7001:1".to_string(),
            query_norm: "量子计算".to_string(),
            ..Default::default()
        }])
        .await
        .unwrap();

    let events = storage.list_user_traffic_events(7001, None, 50).await.unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].tg_user_id, Some(7001));
    assert!(storage.list_user_traffic_events(7002, None, 50).await.unwrap().is_empty());

    let profile = load_user_behavior_profile(storage.as_ref(), 7001, 30, 14.0).await;
    assert_eq!(profile.tg_user_id, 7001);
    assert!(profile.keyword_affinity.iter().any(|(k, _)| k == "量子计算"));
    assert_eq!(profile.category_affinity.get("video").copied(), Some(1.0));
    assert_eq!(profile.peer_affinity.first().map(|(p, _)| *p), Some(-7001));
    assert!(profile.signal_count >= 2);

    let seen = load_user_seen_state(storage.as_ref(), 7001, 30).await;
    assert!(seen.seen_doc_ids.contains(&"msg:-7001:1".to_string()));
    assert!(seen.seen_peer_ids.contains(&-7001));
    assert!(seen.seen_keywords.iter().any(|k| k == "量子计算"));
}
