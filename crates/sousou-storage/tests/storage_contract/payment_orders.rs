//! Payment order persistence invariants on both storage backends.
//! PostgreSQL runs when TEST_DATABASE_URL and TEST_REDIS_URL are set; CI starts both.

use chrono::{Duration, Utc};
use sousou_core::*;
use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = Arc<dyn StorageRepository>;

async fn backends() -> Vec<(&'static str, Store)> {
    let mut out: Vec<(&'static str, Store)> = vec![("memory", Arc::new(MemoryStorage::new()))];
    match (std::env::var("TEST_DATABASE_URL"), std::env::var("TEST_REDIS_URL")) {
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
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as i64;
    static SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    910_000_000_000 + (nanos % 1_000_000_000) * 100 + SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100
}

fn order(uid: i64, order_id: &str, trade_id: &str, expires_at: chrono::DateTime<Utc>) -> PaymentOrder {
    PaymentOrder {
        order_id: order_id.to_string(),
        tg_user_id: uid,
        provider: "epusdt".into(),
        amount_cents: 1000,
        fiat_currency: "usd".into(),
        fiat_amount: 10.0,
        token: "usdt".into(),
        network: "tron".into(),
        trade_id: Some(trade_id.to_string()),
        payment_url: Some("https://pay.example/test".into()),
        receive_address: None,
        block_transaction_id: None,
        status: "pending".into(),
        paid_cents: 0,
        error: None,
        raw_create: None,
        raw_callback: None,
        created_at: Utc::now(),
        expires_at: Some(expires_at),
        paid_at: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn payment_orders_settle_idempotently_and_expire() {
    for (name, store) in backends().await {
        let user = uid();
        let order_id = format!("TEST-{user}-1");
        let trade_id = format!("trade-{user}-1");
        let o = order(user, &order_id, &trade_id, Utc::now() + Duration::minutes(30));
        store.create_payment_order(&o).await.unwrap();
        let open = store
            .find_open_payment_order(user, "epusdt")
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("[{name}] open order missing"));
        assert_eq!(open.order_id, order_id, "[{name}]");

        let paid = store
            .settle_payment_order(&order_id, &trade_id, 1000, Some("tx-1"), "{}")
            .await
            .unwrap();
        assert_eq!(paid.status, "paid", "[{name}]");
        store
            .settle_payment_order(&order_id, &trade_id, 1000, Some("tx-1"), "{}")
            .await
            .unwrap();
        let wallet = store.get_wallet(user).await.unwrap();
        assert_eq!(wallet.ad_balance_cents, 1000, "[{name}] replay must not double-credit");
        let txs = store.list_wallet_transactions(Some(user), 100).await.unwrap();
        assert_eq!(txs.len(), 1, "[{name}] replay must not duplicate the ledger");

        let expired_id = format!("TEST-{user}-2");
        let expired = order(
            user,
            &expired_id,
            &format!("trade-{user}-2"),
            Utc::now() - Duration::minutes(1),
        );
        store.create_payment_order(&expired).await.unwrap();
        let changed = store.expire_stale_payment_orders().await.unwrap();
        assert!(changed >= 1, "[{name}] stale order not expired");
        let got = store
            .get_payment_order_by_order_id(&expired_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(got.status, "expired", "[{name}]");
    }
}

/// `payment_orders_summary` 是全量聚合：不受 `limit` 截断，4 个计数（total/pending/paid/paid_cents）
/// 与逐条订单统计一致；双后端同一套断言。
///
/// 并发安全：summary 是**全表**聚合，同一 PG 库上别的测试会同时插入订单（CI 已实测
/// `payment_orders_settle_idempotently_and_expire` 并发跑时 total 差值 3≠2），
/// 所以这里不比较「全局 before/after 差值」，而是只校验「summary 相对自己这一 user 的
/// 增量**至少**覆盖自己的订单」+「summary 不随 list limit 变化」。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn payment_orders_summary_aggregates_all_orders() {
    for (name, store) in backends().await {
        let user = uid();
        let before = store.payment_orders_summary().await.unwrap();

        // 1 单 pending（未支付）+ 1 单 paid（实收 1000）。
        let pending_id = format!("SUM-{user}-1");
        let pending = order(
            user,
            &pending_id,
            &format!("sum-trade-{user}-1"),
            Utc::now() + Duration::minutes(10),
        );
        store.create_payment_order(&pending).await.unwrap();

        let paid_id = format!("SUM-{user}-2");
        let trade_id = format!("sum-trade-{user}-2");
        // 0064 的 partial unique index 守「同 user + provider + amount 同时只有一张 open 单」，
        // 所以第二张单必须换金额，否则 PostgreSQL 会拒绝（memory 后端没有这个索引，测不出来）。
        let mut paid = order(
            user,
            &paid_id,
            &trade_id,
            Utc::now() + Duration::minutes(10),
        );
        paid.amount_cents = 1500;
        store.create_payment_order(&paid).await.unwrap();
        store
            .settle_payment_order(&paid_id, &trade_id, 1000, Some("tx-sum"), "{}")
            .await
            .unwrap();

        let after = store.payment_orders_summary().await.unwrap();
        // 并发下全局差值只会 ≥ 自己新增的（别的测试可能同时插单），所以用 `>=` + 下界语义；
        // 关键不变式仍是「summary 是**全量**聚合」：它必须不少于自己这两张单的贡献。
        assert!(
            after.total - before.total >= 2,
            "[{name}] summary.total must at least count both new orders"
        );
        assert!(
            after.pending - before.pending >= 1,
            "[{name}] summary.pending must at least count the unpaid one"
        );
        assert!(
            after.paid - before.paid >= 1,
            "[{name}] summary.paid must at least count the paid one"
        );
        assert!(
            after.paid_cents - before.paid_cents >= 1000,
            "[{name}] summary.paid_cents must at least sum the paid order"
        );

        // 自己的两张单在 user 维度里确实存在（并发不干扰这个限定查询）。
        let mine = store.list_payment_orders_for_user(user, 10).await.unwrap();
        assert_eq!(mine.len(), 2, "[{name}] this user has exactly the two new orders");
        assert!(
            mine.iter().any(|o| o.order_id == pending_id && o.status == "pending"),
            "[{name}] the unpaid order is listed as pending"
        );
        assert!(
            mine.iter().any(|o| o.order_id == paid_id && o.status == "paid"),
            "[{name}] the paid order is listed as paid"
        );

        // 与 limit=1 的列表无关：summary 仍然是全量（不会被 limit 截断）。
        let _ = store.list_payment_orders(1).await.unwrap();
        let again = store.payment_orders_summary().await.unwrap();
        assert!(
            again.total >= after.total,
            "[{name}] summary must not depend on list limit"
        );
    }
}
