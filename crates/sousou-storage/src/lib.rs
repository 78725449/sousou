//! 存储 crate 入口：`connect_or_fallback` 与 memory / pg 后端模块。

pub mod memory;
pub mod pg;

pub use memory::MemoryStorage;
pub use pg::PostgresRedisStorage;

use chrono::NaiveDate;
use sousou_core::BalanceKind;
/// 钱包流水行（memory / pg 两个后端的 `push_ledger_src` / `insert_ledger_src` 共用入参，
/// §5.3 T4：8 参收成 1 个 request）。
pub struct LedgerSrcRow<'a> {
    pub tx_id: &'a str,
    pub tg_user_id: i64,
    pub tx_kind: &'a str,
    pub balance: BalanceKind,
    pub amount_cents: i64,
    pub memo: &'a str,
    pub source_ref: &'a str,
    pub earning_day: Option<NaiveDate>,
}

use sousou_core::{AppConfig, StorageRepository};
use std::sync::Arc;
use tracing::{info, warn};

/// Connects to PostgreSQL + Redis if configured and reachable; otherwise falls back cleanly to MemoryStorage.
pub async fn connect_or_fallback(config: &AppConfig) -> Arc<dyn StorageRepository> {
    if let (Some(db_url), Some(redis_url)) = (&config.database_url, &config.redis_url) {
        match PostgresRedisStorage::connect(db_url, redis_url).await {
            Ok(store) => {
                info!("Connected to production PostgreSQL + Redis storage");
                return Arc::new(store);
            }
            Err(err) => {
                warn!(
                    "PostgreSQL/Redis unavailable ({}), falling back to embedded MemoryStorage",
                    err
                );
            }
        }
    } else {
        info!("No DATABASE_URL/REDIS_URL set; starting with embedded MemoryStorage");
    }
    Arc::new(MemoryStorage::new())
}
