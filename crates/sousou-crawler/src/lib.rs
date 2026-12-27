//! 采集 crate 入口：声明模块并转出对外类型。

pub mod ai_review;
pub mod article;
pub mod completion;
pub mod curation;
pub mod discovery;
pub mod discovery_config;
pub mod discovery_queue;
pub mod discovery_sources;
pub mod fetch_adapter;
pub mod incremental_sync;
pub mod mtproto_pool;
pub mod resolver;
pub mod scheduler;
pub mod source_adapters;
pub mod web_mirror;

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
