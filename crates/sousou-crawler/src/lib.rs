//! 采集 crate 入口：**唯一的对外面**。
//!
//! 子模块一律私有（`mod`），外部只能从 crate 根取；下面每个 `pub use` 都是一个
//! 对外承诺。要新增对外符号，写在这里并说明用途——不要为了图省事把模块重新 `pub`。
//! 这里只列**外部（admin / bot / server / 集成测试）真的在用**的符号；内部类型
//! （`ArticleExtractor` / `WebMirrorScraper` / `CrawlCompletionPolicy` / discovery 配置
//! 读写 / `builtin_registry` / `record_links` 等）一律走 `crate::<module>::*` 内部路径。

mod ai_review;
mod article;
mod completion;
mod curation;
mod discovery;
mod discovery_config;
mod discovery_queue;
mod discovery_sources;
mod fetch_adapter;
mod incremental_sync;
mod mtproto_pool;
mod scheduler;
mod source_adapters;
mod web_mirror;

pub use discovery::{extract_seed_usernames, SnowballTarget};
pub use fetch_adapter::{
    FetchAdapter, FetchChannel, FetchInput, FetchOutput, FetchRegistry, SubjectFetchMode,
};
pub use incremental_sync::{buffer_subject_delete, replay_subject_changes, SyncReplaySummary};
pub use discovery_sources::{
    run_discovery_cycle, DiscoveryCycleSummary, DiscoverySourceEntry, DiscoverySourcesConfig,
};
pub use mtproto_pool::{AccountLease, AccountRole, MtprotoAccountPool};
pub use scheduler::ThreeChannelCrawler;

// —— 外部（admin / bot / server / 集成测试）直接用到的入口 ——
pub use curation::{rule_verdict, LanguageScope, PeerSample, Verdict};
pub use discovery_queue::record_and_maybe_harvest;
pub use web_mirror::{deterministic_peer_id, AccountKind, WebMirrorCrawlOutput};
