//! 采集 crate 入口：**唯一的对外面**。
//!
//! 子模块一律私有（`mod`），外部只能从 crate 根取；下面每个 `pub use` 都是一个
//! 对外承诺。要新增对外符号，写在这里并说明用途——不要为了图省事把模块重新 `pub`。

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
mod resolver;
mod scheduler;
mod source_adapters;
mod web_mirror;

pub use article::ArticleExtractor;
pub use completion::CrawlCompletionPolicy;
pub use discovery::{extract_seed_usernames, extract_snowball_targets, SnowballTarget};
pub use fetch_adapter::{
    crawler_registry as fetch_registry, FetchAdapter, FetchChannel, FetchInput, FetchOutput,
    FetchRegistry, SubjectFetchMode,
};
pub use incremental_sync::{apply_pending_overlay, buffer_subject_delete, merge_backfill_output, replay_subject_changes, SyncReplaySummary};
pub use discovery_sources::{
    builtin_registry, load_config as load_discovery_sources_config,
    run_discovery_cycle, save_config as save_discovery_sources_config, DiscoveryCycleSummary,
    DiscoverySourceEntry, DiscoverySourcesConfig, DISCOVERY_SOURCES_KEY,
};
pub use mtproto_pool::{normalize_account_roles, AccountLease, AccountRole, MtprotoAccountPool};
pub use scheduler::ThreeChannelCrawler;
pub use web_mirror::WebMirrorScraper;

// —— 外部（admin / bot / server / 集成测试）直接用到的入口 ——
pub use curation::{rule_verdict, LanguageScope, PeerSample, Verdict};
pub use discovery_queue::{record_and_maybe_harvest, record_links};
pub use discovery_sources::validate_config as validate_discovery_sources_config;
pub use web_mirror::{deterministic_peer_id, AccountKind, WebMirrorCrawlOutput};
