//! 存储 crate 入口：`connect_or_fallback` 与 memory / pg 后端模块。

pub mod memory;
pub mod pg;

pub use memory::MemoryStorage;
pub use pg::PostgresRedisStorage;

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
