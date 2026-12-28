//! Postgres + Redis 存储后端：结构体、连接、错误映射与通用 helper。
//!
//! §3.3 域型布局：按域的 trait 实现各自在 `pg/<域>.rs`；
//! 迁移在 `pg/migrations.rs`；跨域行映射 helper 在本文件（§3.3：`pg/mod.rs` = connect + 行映射 helper）。

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use redis::AsyncCommands;
use redis::aio::ConnectionManager;
use sousou_core::*;
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgPool, Row};
use std::collections::HashMap;
use std::time::Duration;

// 按概念拆出的子模块（§5.3 T1）：迁移
mod migrations;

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
        Self::insert_ledger_src(
            conn,
            &crate::LedgerSrcRow {
                tx_id,
                tg_user_id,
                tx_kind,
                balance,
                amount_cents,
                memo,
                source_ref: "",
                earning_day: None,
            },
        )
        .await
    }

    /// Inserts a ledger row with a source reference (group/bot/invitee/task key).
    async fn insert_ledger_src(conn: &mut sqlx::PgConnection, row: &crate::LedgerSrcRow<'_>) -> Result<bool> {
        let crate::LedgerSrcRow {
            tx_id,
            tg_user_id,
            tx_kind,
            balance,
            amount_cents,
            memo,
            source_ref,
            earning_day,
        } = row;
        let res = sqlx::query(
            "INSERT INTO wallet_transactions (tx_id, tg_user_id, tx_kind, amount_cents, balance_kind, memo, source_ref, earning_day) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (tx_id) DO NOTHING",
        )
        .bind(*tx_id)
        .bind(*tg_user_id)
        .bind(*tx_kind)
        .bind(*amount_cents)
        .bind(balance.as_str())
        .bind(*memo)
        .bind(*source_ref)
        .bind(*earning_day)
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


// ---------------------------------------------------------------------------
// 跨域行映射（row → model）：多个域都做的 `row_to_*`，供各域文件经 `use super::*` 使用
// ---------------------------------------------------------------------------

fn row_to_bot_instance(r: &sqlx::postgres::PgRow) -> BotInstance {
    let drift_json: serde_json::Value = r
        .try_get("profile_drift")
        .unwrap_or_else(|_| serde_json::json!([]));
    let profile_mode: String = r
        .try_get("profile_mode")
        .unwrap_or_else(|_| "full_access".to_string());
    BotInstance {
        bot_username: r.get("bot_username"),
        bot_id: r.try_get::<Option<i64>, _>("bot_id").ok().flatten(),
        owner_tg_uid: r.try_get::<Option<i64>, _>("owner_tg_uid").ok().flatten(),
        bot_name: r.try_get::<String, _>("bot_name").unwrap_or_default(),
        token_cipher: r.try_get::<String, _>("token_cipher").unwrap_or_default(),
        token_masked: r.get("token_masked"),
        profile_mode: BotProfileMode::from_db(&profile_mode),
        companion_bot_username: r.try_get("companion_bot_username").ok().flatten(),
        parent_bot_username: r.try_get("parent_bot_username").ok().flatten(),
        is_active: r.try_get::<bool, _>("is_active").unwrap_or(true),
        profile_aligned: r.try_get::<bool, _>("profile_aligned").unwrap_or(true),
        profile_drift: serde_json::from_value(drift_json).unwrap_or_default(),
        revenue_enabled: r.try_get::<bool, _>("revenue_enabled").unwrap_or(true),
        last_profile_check_at: r.try_get("last_profile_check_at").ok().flatten(),
        last_seen_at: r.try_get("last_seen_at").ok().flatten(),
        total_queries: r.try_get::<i64, _>("total_queries").unwrap_or(0),
        created_at: r.try_get("created_at").unwrap_or_else(|_| Utc::now()),
        updated_at: r.try_get("updated_at").unwrap_or_else(|_| Utc::now()),
    }
}

fn row_to_crawl_meta(value: serde_json::Value) -> CrawlMeta {
    serde_json::from_value(value).unwrap_or_default()
}

impl PostgresRedisStorage {
    fn row_to_search_task(r: &sqlx::postgres::PgRow) -> SearchTask {
        SearchTask {
            id: r.get("id"),
            query_token: r.try_get("query_token").unwrap_or_default(),
            entry_kind: r.try_get("entry_kind").unwrap_or_default(),
            traffic_token: r.try_get("traffic_token").ok().flatten(),
            bot_id: r.try_get("bot_id").unwrap_or(0),
            bot_username: r.try_get("bot_username").unwrap_or_default(),
            chat_id: r.try_get("chat_id").unwrap_or(0),
            chat_title: r.try_get("chat_title").unwrap_or_default(),
            source_group_id: r.try_get("source_group_id").ok().flatten(),
            tg_user_id: r.try_get("tg_user_id").ok().flatten(),
            user_name: r.try_get("user_name").unwrap_or_default(),
            keyword: r.get("keyword"),
            filters: r.try_get("filters").unwrap_or_else(|_| serde_json::json!({})),
            status: r.get("status"),
            result_count: r.try_get("result_count").unwrap_or(0),
            latency_ms: r.try_get("latency_ms").unwrap_or(0),
            message_id: r.try_get("message_id").ok().flatten(),
            revision: r.try_get("revision").unwrap_or(0),
            interaction_count: r.try_get("interaction_count").unwrap_or(0),
            last_interaction_at: r.try_get("last_interaction_at").ok().flatten(),
            error: r.try_get("error").unwrap_or_default(),
            expires_at: r.try_get("expires_at").ok().flatten(),
            created_at: r.try_get("created_at").ok().flatten(),
            updated_at: r.try_get("updated_at").ok().flatten(),
            finished_at: r.try_get("finished_at").ok().flatten(),
        }
    }

    fn row_to_traffic_event(r: &sqlx::postgres::PgRow) -> TrafficEvent {
        TrafficEvent {
            id: r.get("id"),
            event_type: r.get("event_type"),
            occurred_at: r.try_get("occurred_at").ok().flatten(),
            received_at: r.try_get("received_at").ok().flatten(),
            tg_user_id: r.try_get("tg_user_id").ok().flatten(),
            identity_source: r.try_get("identity_source").unwrap_or_default(),
            traffic_token: r.try_get("traffic_token").ok().flatten(),
            search_task_id: r.try_get("search_task_id").ok().flatten(),
            order_id: r.try_get("order_id").ok().flatten(),
            campaign_id: r.try_get("campaign_id").ok().flatten(),
            entry_kind: r.try_get("entry_kind").unwrap_or_default(),
            surface: r.try_get("surface").unwrap_or_default(),
            bot_username: r.try_get("bot_username").unwrap_or_default(),
            source_chat_id: r.try_get("source_chat_id").ok().flatten(),
            source_group_id: r.try_get("source_group_id").ok().flatten(),
            target_kind: r.try_get("target_kind").unwrap_or_default(),
            target_ref: r.try_get("target_ref").unwrap_or_default(),
            target_url: r.try_get("target_url").unwrap_or_default(),
            placement: r.try_get("placement").unwrap_or_default(),
            rank_position: r.try_get::<Option<i16>, _>("rank_position").ok().flatten().map(i32::from),
            query_norm: r.try_get("query_norm").unwrap_or_default(),
            matched_keyword_norm: r.try_get("matched_keyword_norm").unwrap_or_default(),
            attribution_level: r.try_get("attribution_level").unwrap_or_default(),
            meta: r.try_get("meta").unwrap_or_else(|_| serde_json::json!({})),
            dedupe_key: r.try_get("dedupe_key").ok().flatten(),
        }
    }

    fn row_to_peer(row: &sqlx::postgres::PgRow) -> TgPeer {
        TgPeer {
            id: row.get("id"),
            username: row.get("username"),
            invite_hash: row.get("invite_hash"),
            peer_type: row.get("peer_type"),
            title: row.get("title"),
            about: row.get("about"),
            member_count: row.get("member_count"),
            online_count: row.get("online_count"),
            avg_views: row.get("avg_views"),
            active_posters_ratio: row.get("active_posters_ratio"),
            tgcred_score: row.get("tgcred_score"),
            quality_score: row.try_get("quality_score").unwrap_or(0.5),
            impersonation_risk: row.get("impersonation_risk"),
            is_nsfw: row.get("is_nsfw"),
            simhash: row.get::<i64, _>("simhash") as u64,
            status: row.get("status"),
            tier: row.try_get("tier").unwrap_or_default(),
            tier_since: row.try_get("tier_since").ok().flatten(),
            resident_account_id: row.get("resident_account_id"),
            last_crawled_msg_id: row.get("last_crawled_msg_id"),
            last_message_at: row.get("last_message_at"),
            updated_at: row.get("updated_at"),
        }
    }

    fn row_to_ad(r: &sqlx::postgres::PgRow) -> AdCampaign {
        AdCampaign {
            id: r.get("id"),
            owner_tg_uid: r.get("owner_tg_uid"),
            advertiser: r.get("advertiser"),
            placement: r.get("placement"),
            keywords: r.get("keywords"),
            match_mode: r.get("match_mode"),
            title: r.get("title"),
            target_url: r.get("target_url"),
            is_nsfw: r.get("is_nsfw"),
            bid_cpm_cents: r.get("bid_cpm_cents"),
            daily_budget_cents: r.get("daily_budget_cents"),
            spent_today_cents: r.get("spent_today_cents"),
            impressions: r.get::<i64, _>("impressions") as u64,
            clicks: r.get::<i64, _>("clicks") as u64,
            audit_status: r.get("audit_status"),
            is_active: r.get("is_active"),
            total_spent_cents: r.get("total_spent_cents"),
            review_note: r.get("review_note"),
            prepaid: r.try_get("prepaid").unwrap_or(false),
            order_id: r.try_get("order_id").ok().flatten(),
        }
    }

    fn row_to_ad_slot(r: &sqlx::postgres::PgRow) -> AdSlot {
        let rank_prices_cents = r
            .try_get::<serde_json::Value, _>("rank_prices_cents")
            .ok()
            .and_then(|v| serde_json::from_value::<Vec<i64>>(v).ok())
            .unwrap_or_default();
        AdSlot {
            id: r.get("id"),
            slot_key: r.get("slot_key"),
            name: r.get("name"),
            kind: r.get("kind"),
            description: r.try_get("description").unwrap_or_default(),
            price_cents: r.get("price_cents"),
            duration_days: r.get("duration_days"),
            capacity: r.get("capacity"),
            target_chat: r.try_get("target_chat").unwrap_or_default(),
            revenue_share_bps: r.try_get("revenue_share_bps").unwrap_or(0),
            rank_prices_cents,
            enabled: r.get("enabled"),
        }
    }

    fn row_to_ad_order(r: &sqlx::postgres::PgRow) -> AdOrder {
        AdOrder {
            id: r.get("id"),
            owner_tg_uid: r.get("owner_tg_uid"),
            slot_id: r.get("slot_id"),
            request_key: r.try_get("request_key").unwrap_or_default(),
            slot_name: r.get("slot_name"),
            kind: r.get("kind"),
            price_cents: r.get("price_cents"),
            duration_days: r.get("duration_days"),
            target_chat: r.try_get("target_chat").unwrap_or_default(),
            rank_position: r
                .try_get::<Option<i16>, _>("rank_position")
                .ok()
                .flatten()
                .map(i32::from),
            quote_expires_at: r.try_get("quote_expires_at").ok().flatten(),
            quote_snapshot: r
                .try_get::<serde_json::Value, _>("quote_snapshot")
                .unwrap_or_else(|_| serde_json::json!({})),
            title: r.get("title"),
            target_url: r.get("target_url"),
            keyword: r.try_get("keyword").unwrap_or_default(),
            content: r.try_get("content").unwrap_or_default(),
            match_mode: r.try_get("match_mode").unwrap_or_else(|_| "broad".to_string()),
            is_nsfw: r.try_get("is_nsfw").unwrap_or(false),
            revenue_share_bps: r.try_get("revenue_share_bps").unwrap_or(0),
            status: r.get("status"),
            review_note: r.try_get("review_note").unwrap_or_default(),
            reviewed_at: r.try_get("reviewed_at").ok().flatten(),
            starts_at: r.try_get("starts_at").ok().flatten(),
            ends_at: r.try_get("ends_at").ok().flatten(),
            delivered_at: r.try_get("delivered_at").ok().flatten(),
            delivery_message_id: r.try_get("delivery_message_id").ok().flatten(),
            delivery_error: r.try_get("delivery_error").unwrap_or_default(),
            refunded_at: r.try_get("refunded_at").ok().flatten(),
            created_at: r.try_get("created_at").ok().flatten(),
            updated_at: r.try_get("updated_at").ok().flatten(),
        }
    }

    fn row_to_wallet(r: &sqlx::postgres::PgRow) -> WalletAccount {
        WalletAccount {
            tg_user_id: r.get("tg_user_id"),
            ad_balance_cents: r.get("ad_balance_cents"),
            earning_balance_cents: r.get("earning_balance_cents"),
            total_recharged_cents: r.get("total_recharged_cents"),
            total_earned_cents: r.get("total_earned_cents"),
        }
    }

    fn row_to_doc(row: &sqlx::postgres::PgRow) -> IndexedDocument {
        let kind_str: String = row.get("doc_kind");
        let meta_val: serde_json::Value = row.get("media_meta");
        let media_meta: MediaMeta = serde_json::from_value(meta_val).unwrap_or_default();
        IndexedDocument {
            doc_id: row.get("doc_id"),
            doc_kind: DocKind::from_str_lossy(&kind_str).unwrap_or(DocKind::Post),
            peer_id: row.get::<Option<i64>, _>("peer_id").unwrap_or(0),
            peer_username: row.get("peer_username"),
            peer_title: row.get("peer_title"),
            message_id: row.get("message_id"),
            url: row.get("url"),
            title: row.get("title"),
            body: row.get("body"),
            media_codes: row.get("media_codes"),
            media_meta,
            media_fingerprint: row.get::<i64, _>("media_fingerprint") as u64,
            is_nsfw: row.get("is_nsfw"),
            has_vector: row.get("has_vector"),
            tier: row.try_get("tier").unwrap_or_default(),
            views: row.get("views"),
            forwards: row.get("forwards"),
            replies: row.get("replies"),
            reactions: row.try_get("reactions").unwrap_or(0),
            impressions: row.get::<i64, _>("impressions") as u64,
            clicks: row.get::<i64, _>("clicks") as u64,
            simhash: row.get::<i64, _>("simhash") as u64,
            status: row.try_get("status").unwrap_or_else(|_| "indexed".to_string()),
            gate_reason: row.try_get("gate_reason").unwrap_or_default(),
            published_at: row.get("published_at"),
            indexed_at: row.get("indexed_at"),
        }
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
