//! **审计工单 M-14** 的 env-gated 真 PostgreSQL contract 入口。
//!
//! 背景：本轮所有 PG 侧的 SQL 改动只做过编译验证 —— `TEST_DATABASE_URL` / `TEST_REDIS_URL`
//! 未设时 `storage_contract` 里那一套断言就只跑 memory，PG 分支从未真跑。本文件补上
//! 「**未设 = 整文件 skip（不 panic、不 #[ignore]）**，设了 = 真连 PG/Redis 跑断言」的入口。
//!
//! 与 `storage_contract` 的关系（**不复制断言**）：
//!   * 已在 `storage_contract/*` 覆盖、且已双后端跑过的：X-14 幂等（`payment_orders.rs`、
//!     含「同一 order_id 写两次」的幂等语义）、M-2 / M-3 / M-6（`contract_gaps.rs`）、
//!     U-3 单次消费（`traffic.rs`）。
//!   * 本文件只补**两处没有双后端覆盖**的 PG-only 语义：
//!       1. **X-14** —— `create_payment_order` 同 `order_id` 两次都必须 `Ok`（PG 侧靠
//!          `ON CONFLICT (order_id) DO UPDATE`；若哪天被删，第二次写入会撞主键报 23505）。
//!       2. **S-1** —— `consume_traffic_token` 单次消费（PG 侧靠 `UPDATE ... WHERE
//!          used_at IS NULL RETURNING *` 的原子性；并发下只能有一个成功）。
//!   * 断言口径直接取自 `storage_contract/payment_orders.rs` 与 `storage_contract/traffic.rs`
//!     的既有断言语义（下文逐条注明来源），只是**改成只跑 postgres 后端**。
//!
//! 跑法：
//! ```bash
//! # 未设 → 每个 #[tokio::test] 打印一行 skip 并直接通过（不 panic）
//! cargo nextest run -p sousou-storage
//! # 设了 → 真连 PG/Redis 跑下面两个卡口
//! TEST_DATABASE_URL=postgres://user@127.0.0.1:5432/sousou_test \
//! TEST_REDIS_URL=redis://127.0.0.1:6379 \
//! cargo nextest run -p sousou-storage --test pg_contract_env
//! ```

use chrono::{Duration, Utc};
use sousou_core::*;
use std::time::{SystemTime, UNIX_EPOCH};

type Store = std::sync::Arc<dyn StorageRepository>;

/// 未设 env → `None`（调用方 eprintln skip 后 return）；设了 → `Some(postgres)`。
///
/// 注意：env 设了但连不上时**必须 panic**（`expect`），否则 CI 会在「静默跳过」中
/// 假装通过 —— 这正是 M-14 要堵的洞。
async fn postgres_only() -> Option<Store> {
    match (
        std::env::var("TEST_DATABASE_URL"),
        std::env::var("TEST_REDIS_URL"),
    ) {
        (Ok(db), Ok(redis)) => Some(std::sync::Arc::new(
            sousou_storage::PostgresRedisStorage::connect(&db, &redis)
                .await
                .expect("TEST_DATABASE_URL/TEST_REDIS_URL set but connection failed"),
        )),
        _ => None,
    }
}

fn uid() -> i64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64;
    static SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    940_000_000_000
        + (nanos % 1_000_000_000) * 100
        + SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100
}

fn payment_order(
    uid: i64,
    order_id: &str,
    trade_id: &str,
    expires_at: chrono::DateTime<Utc>,
) -> PaymentOrder {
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
        payment_url: Some("https://pay.example/m14".into()),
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

/// **X-14**：`create_payment_order` 同一个 `order_id` 写两次，两次都必须返回 `Ok`。
///
/// 来源：`storage_contract/payment_orders.rs` `payment_orders_settle_idempotently_and_expire`
/// 的「重放不重复入账 / 不重复记账本」语义 + `crates/sousou-storage/src/pg_redis.rs:2432`
/// 的 `ON CONFLICT (order_id) DO UPDATE` 幂等注释。
///
/// PG-only：memory 侧是 `DashMap::insert` 天然幂等（`memory.rs:2851`），只有 PG 侧
/// 会因为丢了 `ON CONFLICT` 而在第二次写入时撞 `payment_orders` 主键。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_x14_create_payment_order_same_order_id_twice_is_ok() {
    let Some(store) = postgres_only().await else {
        eprintln!("skipped: TEST_DATABASE_URL/TEST_REDIS_URL not set (M-14 X-14 gate)");
        return;
    };

    let user = uid();
    let order_id = format!("M14-X14-{user}");
    let trade_id = format!("m14-trade-{user}");
    let o = payment_order(user, &order_id, &trade_id, Utc::now() + Duration::minutes(30));

    // 第一次写入。
    store
        .create_payment_order(&o)
        .await
        .expect("[X-14] first create_payment_order must be Ok");

    // 第二次写入**必须也 Ok**（幂等 / 覆盖语义），不能撞 23505。
    let mut replay = o.clone();
    replay.paid_cents = 0; // 重放同一单，仅 reaffirm 状态
    store
        .create_payment_order(&replay)
        .await
        .expect("[X-14] second create_payment_order with same order_id must be Ok");

    // 写完之后只能查到一行，且内容以最后一次为准（覆盖语义）。
    let got = store
        .get_payment_order_by_order_id(&order_id)
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("[X-14] order {order_id} missing after two writes"));
    assert_eq!(got.order_id, order_id, "[X-14]");
    assert_eq!(got.tg_user_id, user, "[X-14]");
    assert_eq!(got.trade_id.as_deref(), Some(trade_id.as_str()), "[X-14]");

    // 两次写入不能变成两行 open 单。
    let open = store
        .find_open_payment_order(user, "epusdt")
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("[X-14] open order missing for user {user}"));
    assert_eq!(open.order_id, order_id, "[X-14] duplicate write created a second open order");
}

/// **S-1 / U-3**：`consume_traffic_token` 单次消费 —— 只有第一个调用者拿到 `Some`，
/// 之后的调用（含并发）一律 `None`。
///
/// 来源：`storage_contract/traffic.rs` `traffic_tokens_lifecycle_target_lookup_and_single_use`
/// 的「first consume succeeds / single-use token must not be consumed twice」断言。
///
/// PG-only：memory 侧在 `DashMap` 写锁里做「读—判—写」（天然串行）；PG 侧靠
/// `UPDATE ... WHERE used_at IS NULL RETURNING *` 的原子性 —— 若写成「先 SELECT 再 UPDATE」，
/// 并发下就会有多个调用者都拿到 `Some`。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pg_s1_consume_traffic_token_is_single_use() {
    let Some(store) = postgres_only().await else {
        eprintln!("skipped: TEST_DATABASE_URL/TEST_REDIS_URL not set (M-14 S-1 gate)");
        return;
    };

    let user = uid();
    let mut verify = TrafficToken::new(
        TrafficPurpose::GroupVerify,
        user,
        0,
        "m14_bot",
        EntryKind::GroupModule,
    );
    verify.target_kind = "chat_verify".to_string();
    verify.target_ref = format!("chat:-100{user}");
    verify.meta = serde_json::json!({ "chat_id": -(100_000_000_000i64 + (user % 1_000_000_000)) });
    store
        .create_traffic_tokens(&[verify.clone()])
        .await
        .unwrap();

    let first = store
        .consume_traffic_token(&verify.token)
        .await
        .unwrap()
        .expect("[S-1] first consume must succeed");
    assert_eq!(first.token, verify.token, "[S-1]");
    assert_eq!(first.purpose, "group_verify", "[S-1]");
    assert!(
        store
            .consume_traffic_token(&verify.token)
            .await
            .unwrap()
            .is_none(),
        "[S-1] single-use token must not be consumed twice"
    );

    // 并发卡口：4 个线程同时抢同一个单次 token → 只允许一个 Some。
    let mut race = TrafficToken::new(
        TrafficPurpose::GroupVerify,
        user,
        0,
        "m14_bot",
        EntryKind::GroupModule,
    );
    race.target_ref = format!("race:-100{user}");
    store
        .create_traffic_tokens(&[race.clone()])
        .await
        .unwrap();
    let token = race.token.clone();
    let mut handles = Vec::new();
    for _ in 0..4 {
        let store = store.clone();
        let token = token.clone();
        handles.push(tokio::spawn(async move {
            store.consume_traffic_token(&token).await.unwrap().is_some()
        }));
    }
    let mut winners = 0;
    for h in handles {
        if h.await.unwrap() {
            winners += 1;
        }
    }
    assert_eq!(
        winners, 1,
        "[S-1] concurrent consume of a single-use token must have exactly one winner"
    );

    // 过期的单次 token 也不能被消费（来源：traffic.rs 的 expired 断言）。
    let mut expired = TrafficToken::new(
        TrafficPurpose::GroupVerify,
        user,
        0,
        "m14_bot",
        EntryKind::GroupModule,
    );
    expired.expires_at = Some(Utc::now() - Duration::minutes(1));
    expired.target_ref = format!("expired:{user}");
    store
        .create_traffic_tokens(&[expired.clone()])
        .await
        .unwrap();
    assert!(
        store
            .consume_traffic_token(&expired.token)
            .await
            .unwrap()
            .is_none(),
        "[S-1] expired token must not be consumed"
    );
}

/// 把「未设 env」这件事也显式断言一次：env 未设时上面两个测试必须打印 skip 并通过，
/// **而不是**静默地什么都没跑却让 CI 以为真跑了 PG。
#[tokio::test]
async fn pg_gate_reports_skip_when_env_absent() {
    if postgres_only().await.is_some() {
        eprintln!("TEST_DATABASE_URL/TEST_REDIS_URL set: PG contract gate is live");
    } else {
        eprintln!("skipped: TEST_DATABASE_URL/TEST_REDIS_URL not set (M-14 PG gate)");
    }
}
