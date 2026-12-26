//! 统一收益引擎不变量：幂等、上限、归因与日结（MemoryStorage 始终运行，
//! 设置 TEST_DATABASE_URL / TEST_REDIS_URL 时同时验证 PostgreSQL 后端）。

use chrono::{DateTime, Duration, NaiveDate, Utc};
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

fn uid() -> i64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64;
    static SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    900_000_000_000
        + (nanos % 1_000_000_000) * 100
        + SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100
}

fn unique_day() -> NaiveDate {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64;
    NaiveDate::from_ymd_opt(2090, 1, 1).unwrap() + Duration::days((nanos / 1000) % 3000)
}

fn req(uid: i64, amount: i64, kind: &str, tx_id: &str, day: NaiveDate) -> EarningCreditRequest {
    EarningCreditRequest {
        beneficiary_uid: uid,
        amount_cents: amount,
        tx_kind: kind.to_string(),
        tx_id: tx_id.to_string(),
        memo: "test earning".to_string(),
        source_ref: "test".to_string(),
        earning_day: Some(day),
        user_daily_cap_cents: None,
        user_lifetime_cap_cents: None,
        global_daily_cap_cents: None,
    }
}

async fn assert_reconciles(name: &str, store: &Store, user: i64) {
    let wallet = store.get_wallet(user).await.unwrap();
    let txs = store
        .list_wallet_transactions(Some(user), 10_000)
        .await
        .unwrap();
    let sum = |kind: &str| {
        txs.iter()
            .filter(|t| t.balance_kind == kind)
            .map(|t| t.amount_cents)
            .sum::<i64>()
    };
    assert_eq!(
        sum("ad"),
        wallet.ad_balance_cents,
        "[{name}] ad ledger != balance for {user}"
    );
    assert_eq!(
        sum("earning"),
        wallet.earning_balance_cents,
        "[{name}] earning ledger != balance for {user}"
    );
}

fn test_task(
    uid: i64,
    keyword: &str,
    group: Option<i64>,
    at: DateTime<Utc>,
    result_count: i32,
) -> SearchTask {
    SearchTask {
        query_token: format!("test-{uid}-{}-{}", at.timestamp(), result_count),
        entry_kind: if group.is_some() {
            "own_search_group"
        } else {
            "bot_private"
        }
        .to_string(),
        bot_username: "test_bot".to_string(),
        source_group_id: group,
        tg_user_id: Some(uid),
        keyword: keyword.to_string(),
        status: "done".to_string(),
        result_count,
        created_at: Some(at),
        ..Default::default()
    }
}

#[tokio::test]
async fn credit_earning_is_idempotent_and_records_source() {
    for (name, store) in backends().await {
        let user = uid();
        let day = unique_day();
        let tx = format!("test:promo:{user}:{}", day);
        let r = req(user, 100, TX_KIND_PROMO_REWARD, &tx, day);
        assert_eq!(
            store.credit_earning(&r).await.unwrap(),
            EarningCreditOutcome::Credited,
            "{name}"
        );
        assert_eq!(
            store.credit_earning(&r).await.unwrap(),
            EarningCreditOutcome::Duplicate,
            "{name}"
        );
        let w = store.get_wallet(user).await.unwrap();
        assert_eq!(w.earning_balance_cents, 100, "{name}");
        assert_eq!(w.total_earned_cents, 100, "{name}");
        let rows = store
            .list_wallet_transactions(Some(user), 10)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "{name}");
        assert_eq!(rows[0].tx_kind, TX_KIND_PROMO_REWARD, "{name}");
        assert_eq!(rows[0].source_ref, "test", "{name}");
        assert_eq!(rows[0].earning_day, Some(day), "{name}");
        assert_eq!(
            store
                .count_earning_events(user, TX_KIND_PROMO_REWARD, "test")
                .await
                .unwrap(),
            1,
            "{name}"
        );
        assert_eq!(
            store
                .sum_earning_by_kind(user)
                .await
                .unwrap()
                .get(TX_KIND_PROMO_REWARD),
            Some(&100),
            "{name}"
        );
        assert_reconciles(name, &store, user).await;
    }
}

#[tokio::test]
async fn credit_earning_enforces_daily_lifetime_and_global_caps() {
    for (name, store) in backends().await {
        let user = uid();
        let day = unique_day();
        let mut r = req(
            user,
            60,
            TX_KIND_INVITE_REWARD,
            &format!("cap:{user}:1"),
            day,
        );
        r.user_daily_cap_cents = Some(100);
        r.user_lifetime_cap_cents = Some(200);
        assert_eq!(
            store.credit_earning(&r).await.unwrap(),
            EarningCreditOutcome::Credited,
            "{name}"
        );

        let mut over_daily = req(
            user,
            50,
            TX_KIND_INVITE_REWARD,
            &format!("cap:{user}:2"),
            day,
        );
        over_daily.user_daily_cap_cents = Some(100);
        over_daily.user_lifetime_cap_cents = Some(200);
        assert_eq!(
            store.credit_earning(&over_daily).await.unwrap(),
            EarningCreditOutcome::Capped,
            "{name}"
        );

        let next = day + Duration::days(1);
        let mut next_day = req(
            user,
            140,
            TX_KIND_INVITE_REWARD,
            &format!("cap:{user}:3"),
            next,
        );
        next_day.user_daily_cap_cents = Some(500);
        next_day.user_lifetime_cap_cents = Some(200);
        assert_eq!(
            store.credit_earning(&next_day).await.unwrap(),
            EarningCreditOutcome::Credited,
            "{name}"
        );

        let mut over_lifetime = req(
            user,
            1,
            TX_KIND_INVITE_REWARD,
            &format!("cap:{user}:4"),
            next + Duration::days(2),
        );
        over_lifetime.user_daily_cap_cents = Some(500);
        over_lifetime.user_lifetime_cap_cents = Some(200);
        assert_eq!(
            store.credit_earning(&over_lifetime).await.unwrap(),
            EarningCreditOutcome::Capped,
            "{name}"
        );

        let gday = unique_day();
        let a = uid();
        let b = uid();
        let mut first = req(
            a,
            100,
            TX_KIND_CHANNEL_REVENUE,
            &format!("gcap:{a}:1"),
            gday,
        );
        first.global_daily_cap_cents = Some(100);
        assert_eq!(
            store.credit_earning(&first).await.unwrap(),
            EarningCreditOutcome::Credited,
            "{name}"
        );
        let mut second = req(b, 1, TX_KIND_CHANNEL_REVENUE, &format!("gcap:{b}:1"), gday);
        second.global_daily_cap_cents = Some(100);
        assert_eq!(
            store.credit_earning(&second).await.unwrap(),
            EarningCreditOutcome::Capped,
            "{name}"
        );
        assert_eq!(
            store.get_wallet(b).await.unwrap().earning_balance_cents,
            0,
            "{name}"
        );
        assert_reconciles(name, &store, user).await;
        assert_reconciles(name, &store, a).await;
    }
}

#[tokio::test]
async fn referral_attribution_is_first_touch_and_two_level() {
    for (name, store) in backends().await {
        let grand = uid();
        let inviter = uid();
        let invitee = uid();
        assert!(
            attribute_referral(store.as_ref(), inviter, grand, "bot_a")
                .await
                .unwrap(),
            "{name}"
        );
        assert!(
            attribute_referral(store.as_ref(), invitee, inviter, "bot_a")
                .await
                .unwrap(),
            "{name}"
        );
        let r = store
            .get_referral(invitee)
            .await
            .unwrap()
            .expect("referral");
        assert_eq!(r.inviter_uid, inviter, "{name}");
        assert_eq!(r.grand_uid, Some(grand), "{name}");

        let other = uid();
        assert!(
            !attribute_referral(store.as_ref(), invitee, other, "bot_a")
                .await
                .unwrap(),
            "{name}"
        );
        // Reverse/cyclic invitations are rejected (grand -> invitee would form a 3-cycle).
        assert!(
            !attribute_referral(store.as_ref(), grand, invitee, "bot_a")
                .await
                .unwrap(),
            "{name}"
        );
        assert!(store.get_referral(grand).await.unwrap().is_none(), "{name}");
        assert_eq!(
            store
                .get_referral(invitee)
                .await
                .unwrap()
                .unwrap()
                .inviter_uid,
            inviter,
            "{name}"
        );
        assert!(
            !attribute_referral(store.as_ref(), grand, grand, "bot_a")
                .await
                .unwrap(),
            "{name}"
        );

        let old_user = uid();
        let old_inviter = uid();
        let day = unique_day();
        let (start, _) = beijing_day_bounds(day);
        store
            .create_search_task(&test_task(
                old_user,
                "hello",
                None,
                start + Duration::hours(1),
                1,
            ))
            .await
            .unwrap();
        assert!(
            !attribute_referral(store.as_ref(), old_user, old_inviter, "bot_a")
                .await
                .unwrap(),
            "{name}"
        );
        assert!(
            store.get_referral(old_user).await.unwrap().is_none(),
            "{name}"
        );
    }
}

#[tokio::test]
async fn daily_settlement_pays_group_uv_and_search_rebates_once() {
    for (name, store) in backends().await {
        let day = unique_day();
        let (start, _) = beijing_day_bounds(day);
        let at = start + Duration::hours(2);
        let group_id = uid();
        let owner = uid();
        let searcher1 = uid();
        let searcher2 = uid();

        let mut gs = GroupSettings::default();
        gs.chat_id = group_id;
        gs.chat_title = "Test Group".to_string();
        gs.owner_tg_uid = owner;
        store.upsert_group_settings(&gs).await.unwrap();

        for (u, count) in [(searcher1, 2), (searcher2, 1), (owner, 1), (uid(), 0)] {
            store
                .create_search_task(&test_task(u, "keyword", Some(group_id), at, count))
                .await
                .unwrap();
        }

        let grand = uid();
        let inviter = uid();
        let invitee = uid();
        let referral = Referral {
            invitee_uid: invitee,
            inviter_uid: inviter,
            grand_uid: Some(grand),
            source_bot_username: "bot_a".to_string(),
            // Older than the 7-day valid-user window: qualifies for search rebates,
            // but not for the one-time invite reward.
            created_at: start - Duration::days(30),
        };
        store.bind_referral(&referral).await.unwrap();
        for _ in 0..2 {
            store
                .create_search_task(&test_task(invitee, "friend query", None, at, 1))
                .await
                .unwrap();
        }

        let mut rules = EarningRules::default();
        rules.group_uv.cents_per_uv = 10;
        rules.group_uv.group_daily_cap_cents = 0;
        rules.group_uv.global_daily_cap_cents = 0;
        rules.invite.l1_cents = 20;
        rules.invite.l2_cents = 5;
        rules.invite.valid_within_days = 7;
        rules.invite.search_l1_per_valid_cents = 3;
        rules.invite.search_l2_per_valid_cents = 1;
        rules.invite.search_friend_daily_cap_cents = 100;
        rules.invite.search_daily_cap_cents = 0;
        rules.invite.search_lifetime_cap_cents = 0;
        rules.invite.search_global_daily_cap_cents = 0;
        rules.invite.global_daily_cap_cents = 0;

        let first = settle_earnings_day(store.as_ref(), &rules, day)
            .await
            .unwrap();
        assert_eq!(first.group_uv_credited, 1, "{name}");
        assert_eq!(first.search_credited, 2, "{name}");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().earning_balance_cents,
            20,
            "{name}"
        );
        assert_eq!(
            store
                .get_wallet(inviter)
                .await
                .unwrap()
                .earning_balance_cents,
            6,
            "{name}"
        );
        assert_eq!(
            store.get_wallet(grand).await.unwrap().earning_balance_cents,
            2,
            "{name}"
        );

        let again = settle_earnings_day(store.as_ref(), &rules, day)
            .await
            .unwrap();
        assert_eq!(again.credited_cents, 0, "{name}");
        assert_eq!(again.duplicates, 3, "{name}");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().earning_balance_cents,
            20,
            "{name}"
        );
        assert_eq!(
            store
                .get_wallet(inviter)
                .await
                .unwrap()
                .earning_balance_cents,
            6,
            "{name}"
        );
        assert_eq!(
            store.get_wallet(grand).await.unwrap().earning_balance_cents,
            2,
            "{name}"
        );

        let now = Utc::now();
        let invitee2 = uid();
        let r2 = Referral {
            invitee_uid: invitee2,
            inviter_uid: inviter,
            grand_uid: Some(grand),
            source_bot_username: "bot_a".to_string(),
            created_at: now - Duration::hours(1),
        };
        store.bind_referral(&r2).await.unwrap();
        store
            .create_search_task(&test_task(
                invitee2,
                "valid",
                None,
                now - Duration::minutes(30),
                1,
            ))
            .await
            .unwrap();
        save_rules(store.as_ref(), &rules).await.unwrap();
        let settled = settle_earnings(store.as_ref(), now).await.unwrap();
        assert_eq!(settled.invite_credited, 2, "{name}: {settled:?}");
        assert_eq!(
            store
                .get_wallet(inviter)
                .await
                .unwrap()
                .earning_balance_cents,
            6 + 20,
            "{name}"
        );
        assert_eq!(
            store.get_wallet(grand).await.unwrap().earning_balance_cents,
            2 + 5,
            "{name}"
        );
        let replay = settle_earnings(store.as_ref(), now).await.unwrap();
        assert_eq!(replay.invite_credited, 0, "{name}: {replay:?}");
        assert_eq!(
            store
                .get_wallet(inviter)
                .await
                .unwrap()
                .earning_balance_cents,
            26,
            "{name}"
        );
        assert_reconciles(name, &store, owner).await;
        assert_reconciles(name, &store, inviter).await;
        assert_reconciles(name, &store, grand).await;

        rules.promo.enabled = false;
        save_rules(store.as_ref(), &rules).await.unwrap();
        let loaded = load_rules(store.as_ref()).await.unwrap();
        assert_eq!(loaded, rules, "{name}");
    }
}
