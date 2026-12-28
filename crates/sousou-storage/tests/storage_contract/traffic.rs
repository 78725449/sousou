//! 统一流量主干不变量：traffic_tokens 生命周期 / 单次消费 / 目标反查；traffic_events 去重与查询。
//! MemoryStorage 始终运行；设置 TEST_DATABASE_URL / TEST_REDIS_URL 时同时验证 PostgreSQL。

use chrono::{Duration, Utc};
use sousou_core::*;
use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = Arc<dyn StorageRepository>;

async fn backends() -> Vec<(&'static str, Store)> {
    let mut out: Vec<(&'static str, Store)> = vec![("memory", Arc::new(MemoryStorage::new()))];
    match (
        std::env::var("TEST_DATABASE_URL"),
        std::env::var("TEST_REDIS_URL"),
    ) {
        (Ok(db), Ok(redis)) => {
            let pg = PostgresRedisStorage::connect(&db, &redis)
                .await
                .expect("TEST_DATABASE_URL/TEST_REDIS_URL set but connection failed");
            out.push(("postgres", Arc::new(pg)));
        }
        _ => eprintln!("TEST_DATABASE_URL/TEST_REDIS_URL not set: skipping PostgreSQL backend"),
    }
    out
}

fn unique_uid() -> i64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64;
    static SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    810_000_000_000
        + (nanos % 1_000_000_000) * 100
        + SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100
}

#[tokio::test]
async fn traffic_tokens_lifecycle_target_lookup_and_single_use() {
    for (name, store) in backends().await {
        let uid = unique_uid();
        let chat_id = -(1_000_000_000_000i64 + (uid % 1_000_000_000));
        let target_ref = format!("https://t.me/+invite_{uid}");

        let mut verify = TrafficToken::new(
            TrafficPurpose::GroupVerify,
            uid,
            0,
            "test_bot",
            EntryKind::GroupModule,
        );
        verify.target_kind = "chat_verify".to_string();
        verify.target_ref = format!("chat:{chat_id}");
        verify.meta = serde_json::json!({ "chat_id": chat_id });
        verify.created_at = Some(Utc::now() - Duration::seconds(5));

        let mut join = TrafficToken::new(
            TrafficPurpose::GroupJoin,
            uid,
            0,
            "test_bot",
            EntryKind::GroupModule,
        );
        join.target_kind = "telegram_invite".to_string();
        join.target_ref = target_ref.clone();
        join.target_url = target_ref.clone();
        join.created_at = Some(Utc::now());

        store
            .create_traffic_tokens(&[verify.clone(), join.clone()])
            .await
            .unwrap();

        let got = store.get_traffic_token(&verify.token).await.unwrap().unwrap();
        assert_eq!(got.purpose, "group_verify", "[{name}]");
        assert_eq!(got.creator_tg_uid, uid, "[{name}]");

        let found = store
            .find_traffic_token_by_target("group_join", &target_ref)
            .await
            .unwrap()
            .expect("join token by invite link");
        assert_eq!(found.token, join.token, "[{name}]");

        let consumed = store
            .consume_traffic_token(&verify.token)
            .await
            .unwrap()
            .expect("first consume succeeds");
        assert_eq!(consumed.token, verify.token, "[{name}]");
        assert!(
            store
                .consume_traffic_token(&verify.token)
                .await
                .unwrap()
                .is_none(),
            "[{name}] single-use token must not be consumed twice"
        );

        let mut expired = TrafficToken::new(
            TrafficPurpose::GroupVerify,
            uid,
            0,
            "test_bot",
            EntryKind::GroupModule,
        );
        expired.expires_at = Some(Utc::now() - Duration::minutes(1));
        expired.target_ref = format!("expired:{uid}");
        store.create_traffic_tokens(&[expired.clone()]).await.unwrap();
        assert!(
            store
                .consume_traffic_token(&expired.token)
                .await
                .unwrap()
                .is_none(),
            "[{name}] expired token must not be consumed"
        );
    }
}

#[tokio::test]
async fn traffic_events_dedupe_and_task_timeline_projection() {
    for (name, store) in backends().await {
        let uid = unique_uid();
        let task_id = 9_000_000_000i64 + (uid % 1_000_000_000);
        let keyword = format!("traffic_test_{uid}");
        let actor = ActorContext {
            tg_user_id: Some(uid),
            identity_source: IdentitySource::TelegramCallback,
            bot_id: 0,
            bot_username: "test_bot".to_string(),
            chat_id: Some(-100),
            chat_type: ChatKind::Supergroup,
            entry_kind: EntryKind::OwnSearchGroup,
            display_name: "tester".to_string(),
        };
        let trace = TrafficRef {
            traffic_token: Some(format!("ttoken_{uid}")),
            search_task_id: Some(task_id),
            order_id: Some(42),
            campaign_id: None,
        };

        let mut impression = TrafficEvent::new(TRAFFIC_EVENT_IMPRESSION, &actor, &trace)
            .with_surface("search")
            .with_target("ad_order", "42", "https://t.me/ad_target")
            .with_placed("keyword_rank", Some(1))
            .with_dedupe(format!("test:imp:{uid}"));
        impression.query_norm = keyword.clone();
        impression.matched_keyword_norm = keyword.clone();

        let mut duplicate = impression.clone();
        duplicate.event_type = TRAFFIC_EVENT_IMPRESSION.to_string();

        let mut click = impression.clone();
        click.event_type = TRAFFIC_EVENT_CLICK.to_string();
        click.dedupe_key = None;

        store
            .record_traffic_events(&[impression, duplicate, click])
            .await
            .unwrap();

        let events = store
            .list_traffic_events(Some(task_id), None, 50)
            .await
            .unwrap();
        let impressions = events
            .iter()
            .filter(|e| e.event_type == TRAFFIC_EVENT_IMPRESSION)
            .count();
        let clicks = events
            .iter()
            .filter(|e| e.event_type == TRAFFIC_EVENT_CLICK)
            .count();
        assert_eq!(impressions, 1, "[{name}] duplicate dedupe_key must collapse");
        assert_eq!(clicks, 1, "[{name}] click remains a separate event");

        let timeline = store.list_search_task_events(task_id, 50).await.unwrap();
        assert_eq!(timeline.len(), 2, "[{name}] task timeline is a traffic_events projection");
        assert!(timeline.iter().all(|e| e.task_id == task_id), "[{name}]");
    }
}
