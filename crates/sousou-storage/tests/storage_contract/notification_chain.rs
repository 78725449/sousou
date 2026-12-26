//! E04 通知资格链：退订 / 去重 / 频控 / 静默时段 / 关键通知直达（Memory 始终运行；PG 配置时运行）。

use chrono::{DateTime, Duration, TimeZone, Utc};
use serde_json::json;
use sousou_core::notify::{
    enqueue_notify_event_at, NotifyDecision, NotifyEvent, NotifySuppression,
};
use sousou_core::*;
use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = Arc<dyn StorageRepository>;

async fn backends() -> Vec<(&'static str, Store)> {
    let mut out: Vec<(&'static str, Store)> = vec![("memory", Arc::new(MemoryStorage::new()))];
    if let (Ok(db), Ok(redis)) = (
        std::env::var("TEST_DATABASE_URL"),
        std::env::var("TEST_REDIS_URL"),
    ) {
        out.push((
            "postgres",
            Arc::new(
                PostgresRedisStorage::connect(&db, &redis)
                    .await
                    .expect("connect"),
            ),
        ));
    }
    out
}

fn nonce() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        % 100_000_000
}

fn unique_uid() -> i64 {
    700_000_000 + nonce() as i64
}

fn unique_bot() -> String {
    format!("notify_chain_bot_{}", nonce())
}

fn beijing(y: i32, mo: u32, d: u32, h: u32, min: u32) -> DateTime<Utc> {
    sousou_core::earning::beijing_tz()
        .with_ymd_and_hms(y, mo, d, h, min, 0)
        .unwrap()
        .with_timezone(&Utc)
}

#[tokio::test]
async fn dedupe_blocks_same_event_identity() {
    for (name, store) in backends().await {
        let uid = unique_uid();
        let bot = unique_bot();
        let event = NotifyEvent::new(
            "withdrawal_paid",
            json!({"金额": "1.00", "链": "TRON", "哈希": "abc"}),
            format!("notify_chain:dedupe:{uid}"),
        );
        let first = enqueue_notify_event_at(store.as_ref(), &bot, uid, &event, Utc::now())
            .await
            .unwrap();
        assert!(matches!(first, NotifyDecision::Queued { .. }), "[{name}] {first:?}");
        let second = enqueue_notify_event_at(store.as_ref(), &bot, uid, &event, Utc::now())
            .await
            .unwrap();
        assert_eq!(
            second,
            NotifyDecision::Suppressed(NotifySuppression::Duplicate),
            "[{name}]"
        );
        let jobs = store.claim_due_bot_jobs(&bot, "owner", 10, 60).await.unwrap();
        assert_eq!(jobs.iter().filter(|j| j.chat_id == uid).count(), 1, "[{name}]");
    }
}

#[tokio::test]
async fn digest_respects_opt_out_and_frequency_cap() {
    for (name, store) in backends().await {
        let uid = unique_uid();
        let bot = unique_bot();
        let now = Utc::now();
        let event = NotifyEvent::new(
            "daily_digest",
            json!({"日期": "2026-12-22", "热词": "—", "新上榜": "—", "推荐": "—"}),
            format!("digest:{}:a", uid),
        );

        // 无偏好记录 = 未订阅日报，默认拒绝。
        let d = enqueue_notify_event_at(store.as_ref(), &bot, uid, &event, now)
            .await
            .unwrap();
        assert_eq!(d, NotifyDecision::Suppressed(NotifySuppression::OptedOut), "[{name}]");

        // 订阅但关闭非关键通知总开关，仍然拒绝。
        store
            .upsert_user_preference(&UserPreference {
                tg_user_id: uid,
                digest_subscribed: true,
                notifications_enabled: false,
                ..Default::default()
            })
            .await
            .unwrap();
        let d = enqueue_notify_event_at(store.as_ref(), &bot, uid, &event, now)
            .await
            .unwrap();
        assert_eq!(d, NotifyDecision::Suppressed(NotifySuppression::OptedOut), "[{name}]");

        // 订阅 + 总开关打开：首条入队；同日不同事件身份仍被频控拦截。
        store
            .upsert_user_preference(&UserPreference {
                tg_user_id: uid,
                digest_subscribed: true,
                notifications_enabled: true,
                ..Default::default()
            })
            .await
            .unwrap();
        let d1 = enqueue_notify_event_at(store.as_ref(), &bot, uid, &event, now)
            .await
            .unwrap();
        assert!(matches!(d1, NotifyDecision::Queued { .. }), "[{name}] {d1:?}");
        let second_event = NotifyEvent::new(
            "daily_digest",
            json!({"日期": "2026-12-22", "热词": "—", "新上榜": "—", "推荐": "—"}),
            format!("digest:{}:b", uid),
        );
        let d2 = enqueue_notify_event_at(
            store.as_ref(),
            &bot,
            uid,
            &second_event,
            now + Duration::seconds(1),
        )
        .await
        .unwrap();
        assert_eq!(
            d2,
            NotifyDecision::Suppressed(NotifySuppression::FrequencyCap),
            "[{name}]"
        );

        // 次日同一模板允许重新入队（日上限与最小间隔都按窗口计算）。
        let next_day = NotifyEvent::new(
            "daily_digest",
            json!({"日期": "2026-12-23", "热词": "—", "新上榜": "—", "推荐": "—"}),
            format!("digest:{}:next", uid),
        );
        let d3 = enqueue_notify_event_at(
            store.as_ref(),
            &bot,
            uid,
            &next_day,
            now + Duration::days(1),
        )
        .await
        .unwrap();
        assert!(matches!(d3, NotifyDecision::Queued { .. }), "[{name}] {d3:?}");
    }
}

#[tokio::test]
async fn quiet_hours_defer_non_critical_but_transactional_stays_immediate() {
    for (name, store) in backends().await {
        let uid = unique_uid();
        let bot = unique_bot();
        let late = beijing(2026, 12, 22, 23, 30);
        let morning = beijing(2026, 12, 23, 9, 0);

        store
            .upsert_user_preference(&UserPreference {
                tg_user_id: uid,
                digest_subscribed: true,
                notifications_enabled: true,
                ..Default::default()
            })
            .await
            .unwrap();
        let digest = NotifyEvent::new(
            "daily_digest",
            json!({"日期": "2026-12-22", "热词": "—", "新上榜": "—", "推荐": "—"}),
            format!("digest:{}:quiet", uid),
        );
        match enqueue_notify_event_at(store.as_ref(), &bot, uid, &digest, late)
            .await
            .unwrap()
        {
            NotifyDecision::Queued {
                run_at,
                deferred_for_quiet_hours,
                ..
            } => {
                assert!(deferred_for_quiet_hours, "[{name}]");
                assert_eq!(run_at, morning, "[{name}]");
            }
            other => panic!("[{name}] digest should queue deferred, got {other:?}"),
        }

        // 关闭非关键通知后，账号/交易关键通知仍立即送达且不受静默时段影响。
        store
            .upsert_user_preference(&UserPreference {
                tg_user_id: uid,
                digest_subscribed: false,
                notifications_enabled: false,
                ..Default::default()
            })
            .await
            .unwrap();
        let critical = NotifyEvent::new(
            "withdrawal_paid",
            json!({"金额": "1.00", "链": "TRON", "哈希": "abc"}),
            format!("withdrawal:{}:quiet", uid),
        );
        match enqueue_notify_event_at(store.as_ref(), &bot, uid, &critical, late)
            .await
            .unwrap()
        {
            NotifyDecision::Queued {
                run_at,
                deferred_for_quiet_hours,
                ..
            } => {
                assert!(!deferred_for_quiet_hours, "[{name}]");
                assert_eq!(run_at, late, "[{name}]");
            }
            other => panic!("[{name}] critical notification should queue immediately, got {other:?}"),
        }
    }
}
