//! 双后端契约测试（原 20 个独立集成测试文件，合并为一个测试目标以只链接 1 次）。
//! 各子模块内容未改动，仍是独立模块（use/helper 不会互相污染）。
//! PostgreSQL 后端在 TEST_DATABASE_URL/TEST_REDIS_URL 都设置时才启用。
//!
//! M-14：`storage_contract/backends.rs` 是新的双后端工厂（memory 恒跑 + env-gated PG），
//! `storage_contract/contract_gaps.rs` 补上本轮审计点名、此前只在 PG 上编译验证过的
//! 三个方法（M-2 `list_ad_revenue_candidates` / M-3 `search_peers_admin` /
//! M-6 `bot_daily_growth`）的双后端契约。纯 PG-only 卡口见 `tests/pg_contract_env.rs`。

#[path = "storage_contract/adapter_health.rs"]
mod adapter_health;

#[path = "storage_contract/ads.rs"]
mod ads;

#[path = "storage_contract/annotations.rs"]
mod annotations;

#[path = "storage_contract/bot_menu.rs"]
mod bot_menu;

#[path = "storage_contract/collector.rs"]
mod collector;

// M-14：本轮审计点名、此前只在 PG 上编译验证过的三个方法的双后端契约。
#[path = "storage_contract/contract_gaps.rs"]
mod contract_gaps;

#[path = "storage_contract/crawl_lease.rs"]
mod crawl_lease;

#[path = "storage_contract/crawl_queue.rs"]
mod crawl_queue;

#[path = "storage_contract/earning.rs"]
mod earning;

#[path = "storage_contract/incremental_sync.rs"]
mod incremental_sync;

#[path = "storage_contract/index_stats.rs"]
mod index_stats;

#[path = "storage_contract/ledger.rs"]
mod ledger;

#[path = "storage_contract/notification_chain.rs"]
mod notification_chain;

#[path = "storage_contract/payment_orders.rs"]
mod payment_orders;

#[path = "storage_contract/publish.rs"]
mod publish;

#[path = "storage_contract/rate_limit_budget.rs"]
mod rate_limit_budget;

#[path = "storage_contract/shared_index_catalog.rs"]
mod shared_index_catalog;

#[path = "storage_contract/side_effect_queue.rs"]
mod side_effect_queue;

#[path = "storage_contract/traffic.rs"]
mod traffic;

#[path = "storage_contract/trends.rs"]
mod trends;

#[path = "storage_contract/user_profile.rs"]
mod user_profile;

/// 跨测试的 crawl 队列表锁（`crawl_queue` / `crawl_lease` / `incremental_sync` 共用，TD-025）。
///
/// `requeue_stale_crawls` 是**全局**批处理（`UPDATE crawl_submissions ... WHERE processed_at <
/// NOW() - interval`），会把其它测试刚 `finish` 的行也重新排队 —— 两个测试并发跑同一个 PG
/// 库就会互抢。锁放在**根模块**（子模块用 `crate::CRAWL_QUEUE_LOCK`），全 crate 一份。
///
/// 2026-12-31 续：`purge_crawl_sync_changes(0)`（`incremental_sync` 的 TTL 清理用例）也
/// 是全局批处理（`DELETE FROM crawl_sync_changes WHERE applied_at IS NOT NULL ...`），
/// 会把同文件 `checkpoint_gaps_and_sync_change_buffer_roundtrip` 刚写入的 delete 墓碑
/// （`applied_at` 已置）顺手删掉 → `left: 0, right: 1` 偶发红（CI run 52785584774）。
/// 两个用例都改拿同一把锁串行。
pub static CRAWL_QUEUE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
