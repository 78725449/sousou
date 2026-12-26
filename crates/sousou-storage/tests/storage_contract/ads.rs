//! 统一广告系统不变量：广告位目录 → 订单状态机 → 搜索投放影子 → 外部投放/退款 → 频道分成。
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

fn uid() -> i64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64;
    static SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    700_000_000_000
        + (nanos % 1_000_000_000) * 100
        + SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100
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

async fn add_slot(
    store: &Store,
    kind: &str,
    price_cents: i64,
    duration_days: i32,
    capacity: i32,
    target_chat: &str,
    revenue_share_bps: i32,
) -> AdSlot {
    let id = uid();
    store
        .upsert_ad_slot(&AdSlot {
            id: 0,
            slot_key: format!("test_{kind}_{id}"),
            name: format!("测试{kind}"),
            kind: kind.to_string(),
            description: "integration".into(),
            price_cents,
            duration_days,
            capacity,
            target_chat: target_chat.to_string(),
            revenue_share_bps,
            rank_prices_cents: Vec::new(),
            enabled: true,
        })
        .await
        .unwrap()
}

fn order_draft(slot_id: i64, key: &str, keyword: &str, target_chat: &str) -> AdOrderDraft {
    AdOrderDraft {
        slot_id,
        request_key: key.to_string(),
        title: "测试广告".into(),
        target_url: "https://t.me/example".into(),
        keyword: keyword.to_string(),
        content: "统一广告系统测试".into(),
        match_mode: "broad".into(),
        is_nsfw: false,
        target_chat: target_chat.to_string(),
        rank_position: None,
        ..Default::default()
    }
}

async fn create_paid_order(store: &Store, owner: i64, draft: &AdOrderDraft) -> AdOrder {
    let order = store.create_ad_order(owner, draft).await.unwrap();
    store.pay_ad_order(order.id, owner).await.unwrap()
}

#[tokio::test]
async fn ad_slot_catalog_is_six_kinds_and_crud_is_safe() {
    for (name, store) in backends().await {
        let slots = store.list_ad_slots(true).await.unwrap();
        for kind in [
            AD_KIND_KEYWORD_RANK,
            AD_KIND_BRAND_CERT,
            AD_KIND_SEARCH_TOP_CAROUSEL,
            AD_KIND_SEARCH_BOTTOM_BUTTON,
            AD_KIND_GROUP_PINNED_CAROUSEL,
            AD_KIND_CHANNEL_AD,
        ] {
            assert!(
                slots.iter().any(|s| s.kind == kind),
                "[{name}] missing default catalog kind {kind}"
            );
        }

        let key = format!("slot_crud_{}", uid());
        let mut slot = store
            .upsert_ad_slot(&AdSlot {
                id: 0,
                slot_key: key.clone(),
                name: "待启用频道广告".into(),
                kind: AD_KIND_CHANNEL_AD.into(),
                description: String::new(),
                price_cents: 500,
                duration_days: 7,
                capacity: 2,
                target_chat: String::new(),
                revenue_share_bps: 2_000,
                rank_prices_cents: Vec::new(),
                enabled: false,
            })
            .await
            .unwrap();
        assert!(!slot.enabled, "[{name}] new slot starts disabled");

        slot.enabled = true;
        assert!(
            store.upsert_ad_slot(&slot).await.is_err(),
            "[{name}] external slot must not enable without target"
        );

        slot.enabled = false;
        slot.target_chat = format!("-{}", uid());
        slot.enabled = true;
        let saved = store.upsert_ad_slot(&slot).await.unwrap();
        assert!(saved.enabled, "[{name}]");
        assert_eq!(saved.target_chat, slot.target_chat, "[{name}]");

        let mut duplicate = saved.clone();
        duplicate.id = 0;
        assert!(
            store.upsert_ad_slot(&duplicate).await.is_err(),
            "[{name}] duplicate slot_key must be rejected"
        );

        assert!(
            store.delete_ad_slot(saved.id).await.unwrap(),
            "[{name}] unused slot deletes"
        );
        assert!(
            store.get_ad_slot(saved.id).await.unwrap().is_none(),
            "[{name}]"
        );
    }
}

#[tokio::test]
async fn ad_order_creation_is_idempotent_and_payment_is_balance_aware() {
    for (name, store) in backends().await {
        let owner = uid();
        store
            .credit_ad_wallet(owner, 1_000, &format!("dep:{owner}"), "test deposit")
            .await
            .unwrap();
        let slot = add_slot(&store, AD_KIND_SEARCH_TOP_CAROUSEL, 300, 7, 1, "", 0).await;

        let key = format!("order:{owner}");
        let order = store
            .create_ad_order(owner, &order_draft(slot.id, &key, "Alpha", ""))
            .await
            .unwrap();
        assert_eq!(order.status, AD_ORDER_PENDING_PAYMENT, "[{name}]");
        assert_eq!(order.price_cents, 300, "[{name}] price snapshot");
        assert_eq!(order.owner_tg_uid, owner, "[{name}]");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            1_000,
            "[{name}] create must not debit before pay"
        );

        let replay = store
            .create_ad_order(owner, &order_draft(slot.id, &key, "Alpha", ""))
            .await
            .unwrap();
        assert_eq!(replay.id, order.id, "[{name}] request_key is idempotent");
        assert_eq!(replay.status, AD_ORDER_PENDING_PAYMENT, "[{name}]");

        let paid = store.pay_ad_order(order.id, owner).await.unwrap();
        assert_eq!(paid.status, AD_ORDER_PENDING_REVIEW, "[{name}]");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            700,
            "[{name}] paid debit"
        );
        let paid_again = store.pay_ad_order(order.id, owner).await.unwrap();
        assert_eq!(paid_again.id, order.id, "[{name}] pay is idempotent");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            700,
            "[{name}] replay pay must not charge again"
        );
        let txs = store
            .list_wallet_transactions(Some(owner), 100)
            .await
            .unwrap();
        assert_eq!(
            txs.iter().filter(|t| t.tx_kind == "ad_purchase").count(),
            1,
            "[{name}] one prepaid ledger entry"
        );

        let full = store
            .create_ad_order(
                owner,
                &order_draft(slot.id, &format!("full:{owner}"), "Alpha", ""),
            )
            .await;
        assert!(full.is_err(), "[{name}] same keyword capacity exhausted");

        let other_kw = store
            .create_ad_order(
                owner,
                &order_draft(slot.id, &format!("other:{owner}"), "Beta", ""),
            )
            .await
            .unwrap();
        assert_eq!(other_kw.status, AD_ORDER_PENDING_PAYMENT, "[{name}]");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            700,
            "[{name}] pending order does not debit"
        );
        let other_paid = store.pay_ad_order(other_kw.id, owner).await.unwrap();
        assert_eq!(other_paid.status, AD_ORDER_PENDING_REVIEW, "[{name}]");
        assert_eq!(other_paid.keyword, "beta", "[{name}] keyword normalized");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            400,
            "[{name}] second scoped order debited"
        );

        let poor = uid();
        let poor_order = store
            .create_ad_order(
                poor,
                &order_draft(slot.id, &format!("poor:{poor}"), "Gamma", ""),
            )
            .await
            .unwrap();
        assert_eq!(poor_order.status, AD_ORDER_PENDING_PAYMENT, "[{name}]");
        let refund_err = store
            .refund_ad_order(poor_order.id, "未支付订单")
            .await
            .unwrap_err();
        assert!(
            matches!(refund_err, SousouError::Config(_)),
            "[{name}] unpaid order cannot be refunded"
        );
        assert_eq!(
            store.get_wallet(poor).await.unwrap().ad_balance_cents,
            0,
            "[{name}] refund guard must not credit an unpaid order"
        );
        let err = store.pay_ad_order(poor_order.id, poor).await.unwrap_err();
        assert!(
            matches!(err, SousouError::InsufficientBalance { .. }),
            "[{name}]"
        );
        assert_eq!(
            store
                .get_ad_order(poor_order.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            AD_ORDER_PENDING_PAYMENT,
            "[{name}] insufficient pay leaves order pending"
        );
        store
            .credit_ad_wallet(poor, 300, &format!("dep:{poor}"), "recharge then pay")
            .await
            .unwrap();
        let poor_paid = store.pay_ad_order(poor_order.id, poor).await.unwrap();
        assert_eq!(poor_paid.status, AD_ORDER_PENDING_REVIEW, "[{name}]");
        assert_eq!(
            store.get_wallet(poor).await.unwrap().ad_balance_cents,
            0,
            "[{name}]"
        );

        let disabled = store
            .upsert_ad_slot(&AdSlot {
                id: 0,
                slot_key: format!("disabled_{}", uid()),
                name: "关闭的广告位".into(),
                kind: AD_KIND_SEARCH_TOP_CAROUSEL.into(),
                description: String::new(),
                price_cents: 100,
                duration_days: 7,
                capacity: 1,
                target_chat: String::new(),
                revenue_share_bps: 0,
                rank_prices_cents: Vec::new(),
                enabled: false,
            })
            .await
            .unwrap();
        let err = store
            .create_ad_order(
                owner,
                &order_draft(disabled.id, &format!("off:{owner}"), "", ""),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, SousouError::Config(_)),
            "[{name}] disabled slot rejected"
        );

        assert_reconciles(name, &store, owner).await;
        assert_reconciles(name, &store, poor).await;
    }
}

#[tokio::test]
async fn keyword_rank_inventory_quotes_rank_price_occupancy_and_reminders() {
    for (name, store) in backends().await {
        let owner = uid();
        let keyword = format!("kw{owner}");
        store
            .credit_ad_wallet(owner, 20_000, &format!("dep:{owner}"), "test deposit")
            .await
            .unwrap();
        let mut slot = add_slot(&store, AD_KIND_KEYWORD_RANK, 1_000, 30, 20, "", 0).await;
        slot.rank_prices_cents = (1..=10).map(|n| n * 1_000).collect();
        let slot = store.upsert_ad_slot(&slot).await.unwrap();
        let draft = |rank: i32, key: &str| AdOrderDraft {
            slot_id: slot.id,
            request_key: key.to_string(),
            title: format!("关键词排名 · {keyword} 第{rank}名"),
            target_url: String::new(),
            keyword: keyword.clone(),
            rank_position: Some(rank),
            ..Default::default()
        };

        let order = store
            .create_ad_order(owner, &draft(2, "kwrank:2"))
            .await
            .unwrap();
        assert_eq!(order.status, AD_ORDER_PENDING_PAYMENT, "[{name}]");
        assert_eq!(order.price_cents, 2_000, "[{name}] rank price ladder");
        assert_eq!(order.rank_position, Some(2), "[{name}]");
        assert!(order.quote_expires_at.is_some(), "[{name}] 24h quote");

        // 未支付不占名次，但支付时再次校验并只允许一个占用者。
        let another = store
            .create_ad_order(owner, &draft(2, "kwrank:2b"))
            .await
            .unwrap();
        let paid = store.pay_ad_order(order.id, owner).await.unwrap();
        assert_eq!(paid.status, AD_ORDER_PENDING_REVIEW, "[{name}]");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            18_000,
            "[{name}]"
        );
        let conflict = store.pay_ad_order(another.id, owner).await.unwrap_err();
        assert!(matches!(conflict, SousouError::Config(_)), "[{name}]");
        let blocked = store
            .create_ad_order(owner, &draft(2, "kwrank:2c"))
            .await
            .unwrap_err();
        assert!(matches!(blocked, SousouError::Config(_)), "[{name}]");

        let rank3 = store
            .create_ad_order(owner, &draft(3, "kwrank:3"))
            .await
            .unwrap();
        assert_eq!(rank3.price_cents, 3_000, "[{name}]");
        store.pay_ad_order(rank3.id, owner).await.unwrap();
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            15_000,
            "[{name}]"
        );

        let key = keyword_rank_inventory_key(&keyword, 2);
        store.set_ad_inventory_reminder(owner, &key, true).await.unwrap();
        assert_eq!(store.count_ad_inventory_reminders(&key).await.unwrap(), 1);
        assert!(store
            .list_ad_inventory_reminders(owner)
            .await
            .unwrap()
            .contains(&key));
        store.set_ad_inventory_reminder(owner, &key, false).await.unwrap();
        assert_eq!(store.count_ad_inventory_reminders(&key).await.unwrap(), 0);

        let (from, to) = HotWindow::Today.range(Utc::now());
        for _ in 0..2 {
            store
                .record_search_log(None, None, "test_bot", &keyword, "all", 1, 10, "private")
                .await
                .unwrap();
        }
        assert_eq!(
            store
                .keyword_search_count(&keyword, from, to)
                .await
                .unwrap(),
            2,
            "[{name}]"
        );
        assert_reconciles(name, &store, owner).await;
    }
}

#[tokio::test]
async fn reject_and_refund_are_idempotent() {
    for (name, store) in backends().await {
        let owner = uid();
        store
            .credit_ad_wallet(owner, 500, &format!("dep:{owner}"), "test deposit")
            .await
            .unwrap();
        let slot = add_slot(&store, AD_KIND_SEARCH_BOTTOM_BUTTON, 200, 7, 5, "", 0).await;
        let order = create_paid_order(
            &store,
            owner,
            &order_draft(slot.id, &format!("reject:{owner}"), "", ""),
        )
        .await;
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            300,
            "[{name}]"
        );

        let rejected = store
            .review_ad_order(order.id, false, "落地页不符")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rejected.status, AD_ORDER_REJECTED, "[{name}]");
        assert_eq!(rejected.review_note, "落地页不符", "[{name}]");
        assert!(
            rejected.refunded_at.is_some(),
            "[{name}] rejected order records refund time"
        );
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            500,
            "[{name}] refunded"
        );

        let again = store
            .refund_ad_order(order.id, "重复退款")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again.status, AD_ORDER_REJECTED, "[{name}]");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            500,
            "[{name}] refund replay must not double credit"
        );
        let txs = store
            .list_wallet_transactions(Some(owner), 100)
            .await
            .unwrap();
        assert_eq!(
            txs.iter().filter(|t| t.tx_kind == "ad_refund").count(),
            1,
            "[{name}] one refund ledger entry"
        );
        assert!(
            store.review_ad_order(order.id, true, "").await.is_err(),
            "[{name}] finalized order cannot be reviewed again"
        );
        assert_reconciles(name, &store, owner).await;
    }
}

#[tokio::test]
async fn search_order_builds_prepaid_campaign_without_extra_wallet_charge_and_expires() {
    for (name, store) in backends().await {
        let owner = uid();
        store
            .credit_ad_wallet(owner, 1_000, &format!("dep:{owner}"), "test deposit")
            .await
            .unwrap();
        // 1 day so this test can exercise expiry without expiring other 7-day active orders.
        let slot = add_slot(&store, AD_KIND_SEARCH_TOP_CAROUSEL, 1_000, 1, 3, "", 0).await;
        let order = create_paid_order(
            &store,
            owner,
            &order_draft(slot.id, &format!("search:{owner}"), "hello", ""),
        )
        .await;
        let active = store
            .review_ad_order(order.id, true, "ok")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.status, AD_ORDER_ACTIVE, "[{name}]");
        assert!(
            active.starts_at.is_some() && active.ends_at.is_some(),
            "[{name}]"
        );
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            0,
            "[{name}]"
        );

        let ads = store.list_active_ads(true).await.unwrap();
        let campaign = ads
            .iter()
            .find(|a| a.order_id == Some(order.id))
            .unwrap_or_else(|| {
                panic!("[{name}] approved search order must build a serving shadow")
            });
        assert!(campaign.prepaid, "[{name}] shadow is prepaid");
        assert_eq!(campaign.placement, "search_top", "[{name}]");
        assert!(campaign.keywords.iter().any(|k| k == "hello"), "[{name}]");
        let campaign_id = campaign.id;

        store.charge_ad_impression(campaign_id).await.unwrap();
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            0,
            "[{name}] prepaid shadow must not debit wallet per impression"
        );
        let after_impression = store.get_ad_campaign(campaign_id).await.unwrap().unwrap();
        assert_eq!(after_impression.impressions, 1, "[{name}]");
        assert_eq!(after_impression.total_spent_cents, 0, "[{name}]");

        let expire_at = active.ends_at.unwrap() + Duration::hours(1);
        let expired = store.expire_ad_orders(expire_at).await.unwrap();
        assert!(expired >= 1, "[{name}] order should expire");
        let completed = store.get_ad_order(order.id).await.unwrap().unwrap();
        assert_eq!(completed.status, AD_ORDER_COMPLETED, "[{name}]");
        assert!(
            !store
                .list_active_ads(true)
                .await
                .unwrap()
                .iter()
                .any(|a| a.id == campaign_id),
            "[{name}] expired shadow stops serving"
        );
        assert_reconciles(name, &store, owner).await;
    }
}

#[tokio::test]
async fn external_delivery_issue_manual_deliver_revenue_share_and_refund() {
    for (name, store) in backends().await {
        let owner = uid();
        let beneficiary = uid();
        let chat_id = -1_000_000_000_000i64 - (uid() % 900_000_000_000);
        store
            .upsert_group_settings(&GroupSettings {
                chat_id,
                chat_title: "广告分成测试频道".into(),
                chat_username: None,
                owner_tg_uid: beneficiary,
                trigger_mode: "prefix".into(),
                auto_delete_secs: 60,
                allow_public_index: false,
                safe_mode: false,
                ..Default::default()
            })
            .await
            .unwrap();
        store
            .credit_ad_wallet(owner, 3_000, &format!("dep:{owner}"), "test deposit")
            .await
            .unwrap();
        let slot = add_slot(
            &store,
            AD_KIND_CHANNEL_AD,
            1_000,
            7,
            5,
            &chat_id.to_string(),
            3_000,
        )
        .await;

        let order = create_paid_order(
            &store,
            owner,
            &order_draft(slot.id, &format!("ext:{owner}"), "", ""),
        )
        .await;
        assert_eq!(
            order.target_chat,
            chat_id.to_string(),
            "[{name}] slot target snapshotted"
        );
        let dispatching = store
            .review_ad_order(order.id, true, "ok")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            dispatching.status, AD_ORDER_DISPATCHING,
            "[{name}] external awaits delivery"
        );
        assert!(
            store
                .list_active_ads(true)
                .await
                .unwrap()
                .iter()
                .all(|a| a.order_id != Some(order.id))
        );

        let issue = store
            .mark_ad_order_delivery_issue(order.id, "bot is not admin")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(issue.status, AD_ORDER_DELIVERY_ISSUE, "[{name}]");
        assert_eq!(issue.delivery_error, "bot is not admin", "[{name}]");

        let active = store
            .mark_ad_order_delivered(order.id, Some(777))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.status, AD_ORDER_ACTIVE, "[{name}]");
        assert_eq!(active.delivery_message_id, Some(777), "[{name}]");
        assert!(active.delivery_error.is_empty(), "[{name}]");
        assert!(
            store.refund_ad_order(order.id, "too late").await.is_err(),
            "[{name}] active order cannot be refunded"
        );

        let before = store
            .get_wallet(beneficiary)
            .await
            .unwrap()
            .earning_balance_cents;
        let (credited, credited_cents) = settle_ad_revenues(&*store, Utc::now()).await.unwrap();
        assert!(credited >= 1 && credited_cents >= 300, "[{name}]");
        assert_eq!(
            store
                .get_wallet(beneficiary)
                .await
                .unwrap()
                .earning_balance_cents,
            before + 300,
            "[{name}] 3000 bps of 1000 cents = 300 cents"
        );
        let (credited_again, _) = settle_ad_revenues(&*store, Utc::now()).await.unwrap();
        assert_eq!(credited_again, 0, "[{name}] channel revenue settles once");
        assert_eq!(
            store
                .get_wallet(beneficiary)
                .await
                .unwrap()
                .earning_balance_cents,
            before + 300,
            "[{name}] idempotent revenue credit"
        );

        // 未投放的第二个外部订单可退款，且不参与分成。
        let order2 = create_paid_order(
            &store,
            owner,
            &order_draft(slot.id, &format!("ext2:{owner}"), "", ""),
        )
        .await;
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            1_000,
            "[{name}]"
        );
        store
            .review_ad_order(order2.id, true, "")
            .await
            .unwrap()
            .unwrap();
        let refunded = store
            .refund_ad_order(order2.id, "未投放")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(refunded.status, AD_ORDER_REFUNDED, "[{name}]");
        assert_eq!(
            store.get_wallet(owner).await.unwrap().ad_balance_cents,
            2_000,
            "[{name}]"
        );
        assert!(
            store
                .mark_ad_order_delivered(order2.id, Some(778))
                .await
                .is_err(),
            "[{name}] refunded order cannot be delivered"
        );
        let (_, extra_cents) = settle_ad_revenues(&*store, Utc::now()).await.unwrap();
        assert_eq!(
            extra_cents, 0,
            "[{name}] refunded order yields no further revenue"
        );

        assert_reconciles(name, &store, owner).await;
        assert_reconciles(name, &store, beneficiary).await;
    }
}


#[tokio::test]
async fn keyword_traffic_snapshot_dedupes_task_logs_and_feeds_rank_quotes() {
    for (name, store) in backends().await {
        let owner = uid();
        let keyword = format!("Traffic {} Alpha", owner);
        let norm = normalize_keyword(&keyword);
        let now = Utc::now();
        let task_a = uid();
        let task_b = uid();
        let log_args = |uid: i64, task: i64| {
            (
                Some(uid),
                None,
                "test_bot".to_string(),
                keyword.clone(),
                "all".to_string(),
                1usize,
                10u64,
                "private".to_string(),
                "all".to_string(),
                "full_access".to_string(),
                "own".to_string(),
                "own".to_string(),
                Some(task),
            )
        };
        let (uid, group, bot, kw, cat, count, latency, chat, branch, profile, section, source, task) =
            log_args(owner, task_a);
        store
            .record_search_log_ext(
                uid, group, &bot, &kw, &cat, count, latency, &chat, &branch, &profile,
                &section, &source, task,
            )
            .await
            .unwrap();
        // 同一首屏搜索任务因聚合重跑再次写入时必须幂等。
        store
            .record_search_log_ext(
                uid, group, &bot, &kw, &cat, count, latency, &chat, &branch, &profile,
                &section, &source, task,
            )
            .await
            .unwrap();
        let (uid2, group2, bot2, kw2, cat2, count2, latency2, chat2, branch2, profile2, section2, source2, task2) =
            log_args(owner + 1, task_b);
        store
            .record_search_log_ext(
                uid2,
                group2,
                &bot2,
                &format!("  {}  ", kw2.to_uppercase()),
                &cat2,
                count2,
                latency2,
                &chat2,
                &branch2,
                &profile2,
                &section2,
                &source2,
                task2,
            )
            .await
            .unwrap();

        let (from7, to7) = HotWindow::SevenDays.range(now);
        assert_eq!(
            store.keyword_search_count(&keyword, from7, to7).await.unwrap(),
            2,
            "[{name}] same task log deduped"
        );
        let snap = store
            .keyword_traffic_snapshot(&keyword, AD_KEYWORD_RANK_COUNT, now)
            .await
            .unwrap();
        assert_eq!(snap.seven_day_searches, 2, "[{name}]");
        assert_eq!(snap.seven_day_unique_searchers, 2, "[{name}]");
        assert_eq!(
            snap.pricing_week_searches, 0,
            "[{name}] pricing window excludes the current day"
        );
        let (pw_from, pw_to) = pricing_week_window(now);
        assert_eq!(snap.pricing_week_start, pw_from, "[{name}]");
        assert_eq!(snap.pricing_week_end, pw_to, "[{name}]");
        let tomorrow_after_logs = Utc::now() + Duration::days(1);
        let next_day_snap = store
            .keyword_traffic_snapshot(&keyword, AD_KEYWORD_RANK_COUNT, tomorrow_after_logs)
            .await
            .unwrap();
        assert_eq!(
            next_day_snap.pricing_week_searches, 2,
            "[{name}] next day quote window includes the completed day"
        );

        let mut slot = add_slot(&store, AD_KIND_KEYWORD_RANK, 1_000, 30, 20, "", 0).await;
        slot.rank_prices_cents = (1..=10).map(|n| n * 1_000).collect();
        let slot = store.upsert_ad_slot(&slot).await.unwrap();
        store
            .credit_ad_wallet(owner, 50_000, &format!("dep:{owner}"), "test deposit")
            .await
            .unwrap();

        let quoted = quote_keyword_rank_order(&*store, &slot, owner, &keyword, 2, now)
            .await
            .unwrap();
        assert_eq!(quoted.price_cents, 2_000, "[{name}]");
        assert_eq!(quoted.quote_snapshot["rank"], 2, "[{name}] quote snapshot");
        assert_eq!(
            quoted.quote_snapshot["snapshot"]["seven_day_searches"], 2,
            "[{name}] quote contains traffic snapshot"
        );
        assert_eq!(
            quoted.quote_snapshot["pricing_source"], "rank_price_ladder",
            "[{name}]"
        );
        assert_eq!(quoted.quote_snapshot["pricing_day"], pricing_day_label(now), "[{name}]");

        // 支付后/审核前复用 ad_orders 的创意字段补齐投放链接，不新建订单模型。
        let edited = store
            .update_ad_order_creative(
                quoted.id,
                owner,
                "更新后的标题",
                "https://t.me/example_rank2",
                "更新后的文案",
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(edited.title, "更新后的标题", "[{name}]");
        assert_eq!(edited.target_url, "https://t.me/example_rank2", "[{name}]");
        assert_eq!(edited.content, "更新后的文案", "[{name}]");
        let quoted_paid = store.pay_ad_order(quoted.id, owner).await.unwrap();
        let quoted_active = store
            .review_ad_order(quoted_paid.id, true, "ok")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(quoted_active.status, AD_ORDER_ACTIVE, "[{name}]");

        let draft = AdOrderDraft {
            slot_id: slot.id,
            request_key: format!("kwrank:deliver:{owner}"),
            title: format!("关键词排名 · {keyword} 第1名"),
            target_url: "https://t.me/example".into(),
            keyword: keyword.clone(),
            rank_position: Some(1),
            quoted_price_cents: Some(1_000),
            ..Default::default()
        };
        let active_order = store.create_ad_order(owner, &draft).await.unwrap();
        let paid = store.pay_ad_order(active_order.id, owner).await.unwrap();
        let reviewed = store
            .review_ad_order(paid.id, true, "ok")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reviewed.status, AD_ORDER_ACTIVE, "[{name}]");
        let active = store
            .list_active_keyword_rank_orders(&keyword, Utc::now() + Duration::seconds(1), 10)
            .await
            .unwrap();
        assert_eq!(active.len(), 2, "[{name}] active rank orders");
        assert_eq!(active[0].id, reviewed.id, "[{name}] rank 1 first");
        assert_eq!(active[1].id, quoted_active.id, "[{name}] rank 2 second");
        let active_ads = store.list_active_ads(true).await.unwrap();
        assert!(
            !active_ads.iter().any(|c| {
                c.order_id == Some(reviewed.id) || c.order_id == Some(quoted_active.id)
            }),
            "[{name}] keyword_rank must not enter generic auction shadow"
        );

        let event = TrafficEvent {
            event_type: TRAFFIC_EVENT_IMPRESSION.to_string(),
            order_id: Some(reviewed.id),
            campaign_id: None,
            matched_keyword_norm: norm.clone(),
            query_norm: norm.clone(),
            placement: AD_KIND_KEYWORD_RANK.to_string(),
            rank_position: Some(1),
            surface: "search".to_string(),
            tg_user_id: Some(owner),
            bot_username: "test_bot".to_string(),
            source_group_id: None,
            search_task_id: Some(task_a),
            dedupe_key: Some(format!("imp:ad:{task_a}:{}:1", reviewed.id)),
            ..TrafficEvent::default()
        };
        let click = TrafficEvent {
            event_type: TRAFFIC_EVENT_AD_CLICK.to_string(),
            search_task_id: None,
            dedupe_key: None,
            ..event.clone()
        };
        let combo = TrafficEvent {
            query_norm: format!("扩展 {norm}"),
            search_task_id: Some(task_a + 1),
            dedupe_key: Some(format!("imp:ad:{}:{}:1", task_a + 1, reviewed.id)),
            ..event.clone()
        };
        store
            .record_traffic_events(&[event.clone(), event.clone(), combo, click])
            .await
            .unwrap();
        let tomorrow = Utc::now() + Duration::days(1);
        let snap = store
            .keyword_traffic_snapshot(&keyword, AD_KEYWORD_RANK_COUNT, tomorrow)
            .await
            .unwrap();
        assert_eq!(snap.yesterday_searches, 2, "[{name}]");
        assert_eq!(
            snap.ad_impressions_yesterday, 2,
            "[{name}] same task impression deduped, combo counted separately"
        );
        assert_eq!(snap.related_impressions_yesterday, 1, "[{name}] combo impression");
        assert_eq!(snap.ad_clicks_yesterday, 1, "[{name}]");
        assert_eq!(snap.occupied_ranks, 2, "[{name}]");
        assert_eq!(
            snap.open_ranks,
            AD_KEYWORD_RANK_COUNT as usize - 2,
            "[{name}]"
        );
        assert!(snap.paid_orders_30d >= 1, "[{name}]");

        let inventory_key = keyword_rank_inventory_key(&keyword, 1);
        store
            .set_ad_inventory_reminder(owner, &inventory_key, true)
            .await
            .unwrap();
        let snap = store
            .keyword_traffic_snapshot(&keyword, AD_KEYWORD_RANK_COUNT, now)
            .await
            .unwrap();
        assert_eq!(snap.reminder_count, 1, "[{name}]");
    }
}
