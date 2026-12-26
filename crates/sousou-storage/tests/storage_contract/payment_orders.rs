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
