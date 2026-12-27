//! Postgres + Redis 存储后端：结构体、连接、错误映射与通用 helper。
//!
//! §3.3 域型布局：按域的 trait 实现各自在 `pg/<域>.rs`；
//! 迁移在 `pg/migrations.rs`，跨域共享行映射在 `pg/rows.rs`。

pub(crate) use async_trait::async_trait;
pub(crate) use chrono::{DateTime, NaiveDate, Utc};
pub(crate) use redis::AsyncCommands;
pub(crate) use redis::aio::ConnectionManager;
pub(crate) use sousou_core::*;
pub(crate) use sqlx::postgres::PgPoolOptions;
pub(crate) use sqlx::{Connection, PgPool, Row};
pub(crate) use std::collections::HashMap;
pub(crate) use std::time::Duration;

// 按概念拆出的子模块（§5.3 T2）：迁移 / 跨域共享行映射
mod migrations;
mod rows;
use rows::*;

/// Columns of `ad_campaigns` as `AdCampaign` expects them; `spent_today_cents` reads as 0
/// once the stored spend day is in the past. 自然日口径是北京时间（UTC+8），不是 DB 时区的
/// `CURRENT_DATE`（见 docs/earning-contract.md:18）。
/// A macro so queries can be assembled with `concat!` into `&'static str`.
macro_rules! ad_columns {
    () => {
        "id, owner_tg_uid, advertiser, placement, keywords, match_mode, title, target_url, \
         is_nsfw, bid_cpm_cents, daily_budget_cents, \
         CASE WHEN spent_day = (NOW() AT TIME ZONE 'Asia/Shanghai')::date THEN spent_today_cents ELSE 0 END AS spent_today_cents, \
         impressions, clicks, audit_status, is_active, total_spent_cents, review_note, prepaid, order_id"
    };
}

fn db_err(e: sqlx::Error) -> SousouError {
    SousouError::Storage(e.to_string())
}

/// 0066 §9.4：`menus.brand_name` 撞唯一 → 固定文本 `duplicate brand_name`
/// （后台据此映射 400「品牌名已存在」）。判定走 PG 的错误文本：
/// `duplicate key value violates unique constraint "menus_brand_name_key"` /
/// `... already exists`（只按文本判定，不依赖 sqlx 的 `DatabaseError::code` API）。
fn menu_write_err(e: sqlx::Error) -> SousouError {
    let text = e.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("duplicate key") || lower.contains("unique") || lower.contains("already exists") {
        return SousouError::Storage("duplicate brand_name".into());
    }
    SousouError::Storage(text)
}

async fn load_ingest_metrics_for_update(conn: &mut sqlx::PgConnection) -> Result<IngestMetrics> {
    sqlx::query(
        "INSERT INTO app_settings (key, value) VALUES ($1, '{}'::jsonb) ON CONFLICT (key) DO NOTHING",
    )
    .bind(INGEST_METRICS_SETTING_KEY)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let row = sqlx::query("SELECT value FROM app_settings WHERE key = $1 FOR UPDATE")
        .bind(INGEST_METRICS_SETTING_KEY)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
    let value: serde_json::Value = row.get("value");
    Ok(serde_json::from_value::<IngestMetrics>(value).unwrap_or_default())
}

async fn save_ingest_metrics(conn: &mut sqlx::PgConnection, metrics: &IngestMetrics) -> Result<()> {
    let value = serde_json::to_value(metrics)
        .map_err(|e| SousouError::Storage(format!("serialize ingest metrics failed: {e}")))?;
    sqlx::query("UPDATE app_settings SET value = $2, updated_at = NOW() WHERE key = $1")
        .bind(INGEST_METRICS_SETTING_KEY)
        .bind(value)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

fn ad_slot_db_err(e: sqlx::Error) -> SousouError {
    if e.as_database_error()
        .is_some_and(|d| d.is_unique_violation())
    {
        SousouError::Config("ad_slot: slot_key 已存在".into())
    } else {
        db_err(e)
    }
}

async fn save_adapter_health(
    conn: &mut sqlx::PgConnection,
    health: &AdapterHealth,
) -> Result<()> {
    sqlx::query(
        "UPDATE adapter_health SET state = $2, consecutive_failures = $3, total_successes = $4, \
         total_failures = $5, last_error = $6, last_success_at = $7, last_failure_at = $8, \
         circuit_open_until = $9, probe_until = $10, probe_owner = $11, last_node = $12, \
         version = $13, updated_at = COALESCE($14, NOW()) WHERE adapter_key = $1",
    )
    .bind(&health.adapter_key)
    .bind(health.state.as_str())
    .bind(health.consecutive_failures as i32)
    .bind(health.total_successes as i64)
    .bind(health.total_failures as i64)
    .bind(&health.last_error)
    .bind(health.last_success_at)
    .bind(health.last_failure_at)
    .bind(health.circuit_open_until)
    .bind(health.probe_until)
    .bind(&health.probe_owner)
    .bind(&health.last_node)
    .bind(health.version)
    .bind(health.updated_at)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

fn active_profile_version() -> String {
    let name = std::env::var("VERTICAL_PROFILE").unwrap_or_else(|_| "video".to_string());
    format!("{}@1", name.trim().to_ascii_lowercase())
}

/// Escapes LIKE/ILIKE wildcards in user-supplied search text.
fn escape_like(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

pub struct PostgresRedisStorage {
    pg: PgPool,
    redis: ConnectionManager,
}

impl PostgresRedisStorage {
    /// 默认连接池上限（P-9：保留 `connect` 两参签名，测试与旧调用点不受影响）。
    pub const DEFAULT_MAX_CONNECTIONS: u32 = 16;

    /// 与 `AppConfig::database_max_connections` 同一 env / 同一 clamp 规则；
    /// `connect_or_fallback` 走两参 `connect` 时也能生效。
    fn pool_size_from_env() -> u32 {
        std::env::var("DATABASE_MAX_CONNECTIONS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map(|v| v.clamp(1, 200))
            .unwrap_or(Self::DEFAULT_MAX_CONNECTIONS)
    }

    pub async fn connect(database_url: &str, redis_url: &str) -> Result<Self> {
        Self::connect_with_pool_size(database_url, redis_url, Self::pool_size_from_env()).await
    }

    /// P-9：可配置连接池上限（`AppConfig::database_max_connections`，见 `DATABASE_MAX_CONNECTIONS`）。
    pub async fn connect_with_pool_size(
        database_url: &str,
        redis_url: &str,
        max_connections: u32,
    ) -> Result<Self> {
        let pg = PgPoolOptions::new()
            .max_connections(max_connections.clamp(1, 200))
            .acquire_timeout(Duration::from_secs(4))
            .connect(database_url)
            .await
            .map_err(|e| SousouError::Storage(format!("postgres connect failed: {e}")))?;

        Self::run_migrations(&pg).await?;

        let client = redis::Client::open(redis_url)
            .map_err(|e| SousouError::Storage(format!("redis url invalid: {e}")))?;
        let redis = ConnectionManager::new(client)
            .await
            .map_err(|e| SousouError::Storage(format!("redis connect failed: {e}")))?;

        Ok(Self { pg, redis })
    }

    /// Inserts a ledger row. Returns false when `tx_id` already exists (idempotent replay).
    async fn insert_ledger(
        conn: &mut sqlx::PgConnection,
        tx_id: &str,
        tg_user_id: i64,
        tx_kind: &str,
        balance: BalanceKind,
        amount_cents: i64,
        memo: &str,
    ) -> Result<bool> {
        Self::insert_ledger_src(conn, tx_id, tg_user_id, tx_kind, balance, amount_cents, memo, "", None).await
    }

    /// Inserts a ledger row with a source reference (group/bot/invitee/task key).
    #[allow(clippy::too_many_arguments)]
    async fn insert_ledger_src(
        conn: &mut sqlx::PgConnection,
        tx_id: &str,
        tg_user_id: i64,
        tx_kind: &str,
        balance: BalanceKind,
        amount_cents: i64,
        memo: &str,
        source_ref: &str,
        earning_day: Option<NaiveDate>,
    ) -> Result<bool> {
        let res = sqlx::query(
            "INSERT INTO wallet_transactions (tx_id, tg_user_id, tx_kind, amount_cents, balance_kind, memo, source_ref, earning_day) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (tx_id) DO NOTHING",
        )
        .bind(tx_id)
        .bind(tg_user_id)
        .bind(tx_kind)
        .bind(amount_cents)
        .bind(balance.as_str())
        .bind(memo)
        .bind(source_ref)
        .bind(earning_day)
        .execute(conn)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    /// Refunds a prepaid ad order to the owner's ad wallet (idempotent on tx_id).
    async fn refund_ad_order_wallet(conn: &mut sqlx::PgConnection, order: &AdOrder) -> Result<bool> {
        if order.price_cents <= 0 {
            return Ok(false);
        }
        Self::lock_wallet(conn, order.owner_tg_uid).await?;
        let fresh = Self::insert_ledger(
            conn,
            &format!("adorder:{}:refund", order.id),
            order.owner_tg_uid,
            "ad_refund",
            BalanceKind::Ad,
            order.price_cents,
            &format!("广告订单 #{} 退款", order.id),
        )
        .await?;
        if fresh {
            sqlx::query(
                "UPDATE wallets SET ad_balance_cents = ad_balance_cents + $2, updated_at = NOW() WHERE tg_user_id = $1",
            )
            .bind(order.owner_tg_uid)
            .bind(order.price_cents)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        }
        Ok(fresh)
    }

    /// Ensures a wallet row exists and locks it for the rest of the transaction.
    async fn lock_wallet(conn: &mut sqlx::PgConnection, tg_user_id: i64) -> Result<WalletAccount> {
        sqlx::query("INSERT INTO wallets (tg_user_id) VALUES ($1) ON CONFLICT (tg_user_id) DO NOTHING")
            .bind(tg_user_id)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM wallets WHERE tg_user_id = $1 FOR UPDATE")
            .bind(tg_user_id)
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
        Ok(Self::row_to_wallet(&row))
    }

}


// Keep DateTime import used cleanly
const _: fn() -> DateTime<Utc> = Utc::now;


// 按域拆分的子 trait 实现（§3.3 域型布局）
mod admission;
mod ads_fulfill;
mod ads_orders;
mod ads_slots;
mod annotations;
mod bots;
mod catalog;
mod crawl;
mod earning;
mod hot;
mod menu;
mod moderation;
mod ops;
mod payments;
mod peers;
mod safety;
mod settings;
mod tasks;
mod traffic;
mod users;
mod wallet;
