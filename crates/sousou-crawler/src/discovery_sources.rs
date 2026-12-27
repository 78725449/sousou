//! D01 数据源配置与关键词采集调度：
//! - 配置存 app_settings.discovery_sources（JSON，可在后台设置）；
//! - 关键词来自配置 seed_keywords + 近 7 天热搜词 + 关键词库启用词；
//! - 每个启用来源只通过 SourceRegistry 调用对应适配器，产出统一候选写 discovery_links；
//! - 关键词冷却避免每轮重复向外部搜索；候选是否自动入采集队列由 auto_harvest 决定。

use crate::discovery_queue;
use crate::source_adapters::{
    KeywordSearchSource, MtprotoKeywordSource, SimilarChannelsSource, SnowballSource,
};
use chrono::{Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sousou_core::{
    keyword::normalize_keyword, CrawlSource, DiscoveryRequest, Result,
    SourceRegistry, SousouError, StorageRepository,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const DISCOVERY_SOURCES_KEY: &str = "discovery_sources";
pub const DISCOVERY_KEYWORD_STATE_KEY: &str = "discovery_keyword_state";
const KEYWORD_STATE_MAX_AGE_SECS: i64 = 30 * 24 * 3600;
const KEYWORD_STATE_MAX_ENTRIES: usize = 5000;

fn default_interval_secs() -> u64 {
    1800
}
fn default_keywords_per_cycle() -> usize {
    10
}
fn default_harvest_limit() -> usize {
    50
}
fn default_keyword_cooldown_secs() -> i64 {
    86_400
}
fn default_true() -> bool {
    true
}

/// 一个已配置的数据源条目（对应一个已注册的适配器类型）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiscoverySourceEntry {
    /// 适配器类型：keyword_collect | search_group | third_party_bot | …
    pub kind: CrawlSource,
    /// 渠道名（展示 / 归因；搜索引擎名、搜索 Bot/群 @username）
    #[serde(default)]
    pub provider: String,
    /// 适配器目标：搜索引擎 URL 模板（含 {keyword}）或搜索 Bot/群 @username
    #[serde(default)]
    pub target: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 适配器专属参数：max_pages / reply_timeout_secs / send_start / bound_account
    #[serde(default)]
    pub options: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DiscoverySourcesConfig {
    pub enabled: bool,
    /// 关键词采集周期（秒）
    pub interval_secs: u64,
    /// 每轮最多跑多少个关键词
    pub keywords_per_cycle: usize,
    /// 一轮最多把多少条候选转入采集队列
    pub harvest_limit: usize,
    /// 候选是否自动转采集任务（false 时只沉淀在候选池）
    pub auto_harvest: bool,
    /// 同一关键词冷却时间（秒），避免每轮重复外部搜索
    pub keyword_cooldown_secs: i64,
    /// 运营手工指定的关键词种子（优先于热搜/关键词库）
    pub seed_keywords: Vec<String>,
    pub sources: Vec<DiscoverySourceEntry>,
}

impl Default for DiscoverySourcesConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_secs: default_interval_secs(),
            keywords_per_cycle: default_keywords_per_cycle(),
            harvest_limit: default_harvest_limit(),
            auto_harvest: true,
            keyword_cooldown_secs: default_keyword_cooldown_secs(),
            seed_keywords: Vec::new(),
            sources: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DiscoveryCycleSummary {
    pub keywords: usize,
    pub adapters: usize,
    pub discovered: usize,
    pub recorded: usize,
    pub queued: usize,
    /// RI-02：因适配器熔断/探针在飞而跳过的调用数（不伪装成成功，也不重复计为普通失败）。
    #[serde(default)]
    pub skipped: usize,
    pub errors: usize,
    #[serde(default)]
    pub error_samples: Vec<String>,
}

/// 构建编译期来源注册表：新增来源只需实现 SourceAdapter 并在此注册。
pub fn builtin_registry(pool: Arc<crate::mtproto_pool::MtprotoAccountPool>) -> SourceRegistry {
    let mut registry = SourceRegistry::new();
    registry.register(Arc::new(sousou_core::TextLinkSource));
    registry.register(Arc::new(SnowballSource));
    registry.register(Arc::new(SimilarChannelsSource::new(pool.clone())));
    registry.register(Arc::new(KeywordSearchSource));
    registry.register(Arc::new(MtprotoKeywordSource::search_group(pool.clone())));
    registry.register(Arc::new(MtprotoKeywordSource::third_party_bot(pool)));
    registry
}

pub async fn load_config(storage: &dyn StorageRepository) -> DiscoverySourcesConfig {
    storage
        .get_setting(DISCOVERY_SOURCES_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

pub async fn save_config(
    storage: &dyn StorageRepository,
    config: &DiscoverySourcesConfig,
) -> Result<()> {
    let value = serde_json::to_value(config)
        .map_err(|e| SousouError::Config(format!("序列化数据源配置失败: {e}")))?;
    storage.put_setting(DISCOVERY_SOURCES_KEY, &value).await
}

/// 保存前校验：未知适配器类型 / 非法周期 / 缺目标都在入口拒绝。
pub fn validate_config(registry: &SourceRegistry, config: &DiscoverySourcesConfig) -> Result<()> {
    if config.interval_secs < 60 || config.interval_secs > 7 * 24 * 3600 {
        return Err(SousouError::Config(
            "采集周期需在 60 秒到 7 天之间".into(),
        ));
    }
    if config.keywords_per_cycle == 0 || config.keywords_per_cycle > 100 {
        return Err(SousouError::Config("每轮关键词数需在 1–100 之间".into()));
    }
    if config.harvest_limit == 0 || config.harvest_limit > 500 {
        return Err(SousouError::Config("每轮入队上限需在 1–500 之间".into()));
    }
    if !(0..=30 * 24 * 3600).contains(&config.keyword_cooldown_secs) {
        return Err(SousouError::Config("关键词冷却需在 0–30 天之间".into()));
    }
    for entry in config.sources.iter().filter(|e| e.enabled) {
        let adapter = registry.get(&entry.kind).ok_or_else(|| {
            SousouError::Config(format!("未注册的采集来源适配器: {}", entry.kind.code()))
        })?;
        if !adapter.keyword_driven() {
            return Err(SousouError::Config(format!(
                "来源 {} 不接受关键词输入",
                entry.kind.code()
            )));
        }
        let target = entry.target.trim();
        if target.is_empty() {
            return Err(SousouError::Config(format!(
                "来源 {} 缺少目标（搜索群/Bot 用户名或搜索 URL 模板）",
                entry.kind.code()
            )));
        }
        if entry.kind == CrawlSource::KeywordCollect
            && !(target.starts_with("http://") || target.starts_with("https://"))
        {
            return Err(SousouError::Config(
                "关键词搜索引擎目标必须是 http(s) URL 模板".into(),
            ));
        }
        if matches!(
            entry.kind,
            CrawlSource::SearchGroup | CrawlSource::ThirdPartyBot
        ) && (target.contains(char::is_whitespace) || !target.contains('@') && target.contains('/'))
        {
            return Err(SousouError::Config(
                "搜索群 / 第三方 Bot 目标必须是 @username 或 t.me 链接".into(),
            ));
        }
    }
    Ok(())
}

async fn load_keyword_state(storage: &dyn StorageRepository) -> HashMap<String, i64> {
    storage
        .get_setting(DISCOVERY_KEYWORD_STATE_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value::<HashMap<String, i64>>(value).ok())
        .unwrap_or_default()
}

async fn save_keyword_state(
    storage: &dyn StorageRepository,
    state: &mut HashMap<String, i64>,
    now_ts: i64,
) {
    state.retain(|_, ts| now_ts - *ts <= KEYWORD_STATE_MAX_AGE_SECS);
    if state.len() > KEYWORD_STATE_MAX_ENTRIES {
        let mut rows: Vec<(String, i64)> = state.iter().map(|(k, v)| (k.clone(), *v)).collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.1));
        rows.truncate(KEYWORD_STATE_MAX_ENTRIES);
        *state = rows.into_iter().collect();
    }
    if let Ok(value) = serde_json::to_value(&*state) {
        let _ = storage.put_setting(DISCOVERY_KEYWORD_STATE_KEY, &value).await;
    }
}

/// 选本轮要跑的关键词：显式 override > 运营种子 > 近 7 天热搜 > 关键词库启用词；受冷却约束。
pub async fn select_keyword_seeds(
    storage: &dyn StorageRepository,
    config: &DiscoverySourcesConfig,
    override_keyword: Option<&str>,
) -> Vec<String> {
    if let Some(keyword) = override_keyword.map(str::trim).filter(|k| !k.is_empty()) {
        return vec![keyword.to_string()];
    }
    let limit = config.keywords_per_cycle.max(1);
    let now = Utc::now();
    let state = load_keyword_state(storage).await;
    let cutoff = now.timestamp() - config.keyword_cooldown_secs.max(0);
    let cooling = |keyword: &str| -> bool {
        let key = normalize_keyword(keyword);
        state.get(&key).is_some_and(|ts| *ts > cutoff)
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let push = |keyword: &str, out: &mut Vec<String>, seen: &mut HashSet<String>| -> bool {
        let trimmed = keyword.trim();
        let norm = normalize_keyword(trimmed);
        if norm.is_empty()
            || norm.starts_with('/')
            || norm.chars().count() > 64
            || seen.contains(&norm)
            || cooling(trimmed)
        {
            return false;
        }
        seen.insert(norm);
        out.push(trimmed.to_string());
        out.len() >= limit
    };
    for keyword in &config.seed_keywords {
        if push(keyword, &mut out, &mut seen) {
            return out;
        }
    }
    let lookahead = limit.saturating_mul(4);
    if let Ok(hot) = storage
        .hot_keywords(now - ChronoDuration::days(7), now, lookahead)
        .await
    {
        for (keyword, _) in hot {
            if push(&keyword, &mut out, &mut seen) {
                return out;
            }
        }
    }
    if let Ok(library) = storage.list_keywords(lookahead).await {
        for keyword in library.into_iter().filter(|k| k.enabled) {
            if push(&keyword.title, &mut out, &mut seen) {
                return out;
            }
        }
    }
    out
}

/// 跑一轮关键词采集：每个关键词 × 每个启用的关键词型适配器 → 候选池 →（可选）采集队列。
pub async fn run_discovery_cycle(
    storage: &dyn StorageRepository,
    registry: &SourceRegistry,
    config: &DiscoverySourcesConfig,
    override_keyword: Option<&str>,
) -> Result<DiscoveryCycleSummary> {
    let adapters = enabled_adapters(config);
    let keywords = select_keyword_seeds(storage, config, override_keyword).await;
    let mut summary = DiscoveryCycleSummary {
        keywords: keywords.len(),
        ..Default::default()
    };
    let now_ts = Utc::now().timestamp();
    let mut state = load_keyword_state(storage).await;
    for keyword in &keywords {
        if run_keyword_across_adapters(storage, registry, &adapters, keyword, &mut summary).await {
            state.insert(normalize_keyword(keyword), now_ts);
        }
    }
    if !keywords.is_empty() {
        save_keyword_state(storage, &mut state, now_ts).await;
    }
    if config.auto_harvest && !keywords.is_empty() {
        harvest_candidates(storage, config.harvest_limit.max(1), &mut summary).await;
    }
    Ok(summary)
}

/// 本轮启用的适配器条目（按配置顺序）。
fn enabled_adapters(config: &DiscoverySourcesConfig) -> Vec<&DiscoverySourceEntry> {
    config.sources.iter().filter(|e| e.enabled).collect()
}

/// 候选记录的汇总口径：错误计数与 error_samples 上限。
const ERROR_SAMPLE_LIMIT: usize = 8;

impl DiscoveryCycleSummary {
    /// 追加一条错误样本（最多保留 `ERROR_SAMPLE_LIMIT` 条）。
    fn push_error_sample(&mut self, sample: String) {
        if self.error_samples.len() < ERROR_SAMPLE_LIMIT {
            self.error_samples.push(sample);
        }
    }
}

/// 对一个关键词跑完所有启用的适配器并把结果记入本轮汇总。
/// 返回 `true` 表示至少有一个适配器成功返回 → 该关键词可以记冷却。
async fn run_keyword_across_adapters(
    storage: &dyn StorageRepository,
    registry: &SourceRegistry,
    adapters: &[&DiscoverySourceEntry],
    keyword: &str,
    summary: &mut DiscoveryCycleSummary,
) -> bool {
    // 只有至少一个适配器成功返回才记冷却；全部失败（如暂无 executor）下一轮仍会重试。
    let mut any_adapter_ok = false;
    for entry in adapters {
        summary.adapters += 1;
        let request = build_discovery_request(entry, keyword);
        match registry.discover_one(&entry.kind, &request).await {
            Ok(links) => {
                any_adapter_ok = true;
                if links.is_empty() {
                    continue;
                }
                summary.discovered += links.len();
                record_discovered_links(storage, entry, links, summary).await;
            }
            Err(SousouError::AdapterUnavailable(reason)) => {
                summary.skipped += 1;
                summary.push_error_sample(format!("{} skipped: {reason}", entry.kind.code()));
            }
            Err(e) => {
                summary.errors += 1;
                summary.push_error_sample(format!("{} ({keyword}): {e}", entry.kind.code()));
            }
        }
    }
    any_adapter_ok
}

/// 为一个适配器条目组装本轮的关键词发现请求（provider 缺省回落到 target）。
fn build_discovery_request(entry: &DiscoverySourceEntry, keyword: &str) -> DiscoveryRequest {
    let provider = if entry.provider.trim().is_empty() {
        entry.target.clone()
    } else {
        entry.provider.trim().to_string()
    };
    DiscoveryRequest {
        query: keyword.to_string(),
        keyword: Some(keyword.to_string()),
        provider: Some(provider),
        target: Some(entry.target.clone()),
        options: entry.options.clone(),
        entity_urls: Vec::new(),
    }
}

/// 把一个适配器返回的候选写入候选池，并累计记录/错误口径。
async fn record_discovered_links(
    storage: &dyn StorageRepository,
    entry: &DiscoverySourceEntry,
    links: Vec<sousou_core::DiscoveryLink>,
    summary: &mut DiscoveryCycleSummary,
) {
    match discovery_queue::record_links(storage, &links).await {
        Ok(recorded) => summary.recorded += recorded,
        Err(e) => {
            summary.errors += 1;
            summary.push_error_sample(format!("{} 记录候选失败: {e}", entry.kind.code()));
        }
    }
}

/// 视配置把候选池里的候选转入采集任务（`auto_harvest`），失败只记账不中断本轮。
async fn harvest_candidates(
    storage: &dyn StorageRepository,
    harvest_limit: usize,
    summary: &mut DiscoveryCycleSummary,
) {
    match discovery_queue::record_and_maybe_harvest(storage, &[], harvest_limit, true).await {
        Ok((_, queued)) => summary.queued = queued,
        Err(e) => {
            summary.errors += 1;
            summary.push_error_sample(format!("候选入队失败: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use sousou_core::{DiscoveryLink, Result, SourceAdapter};
    use sousou_storage::MemoryStorage;

    struct FakeKeywordAdapter {
        calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait]
    impl SourceAdapter for FakeKeywordAdapter {
        fn kind(&self) -> CrawlSource {
            CrawlSource::KeywordCollect
        }
        async fn discover(&self, request: &DiscoveryRequest) -> Result<Vec<DiscoveryLink>> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(vec![DiscoveryLink::candidate(
                request.query.clone(),
                CrawlSource::KeywordCollect,
                request.provider_or("fake"),
                "found_chan",
                "Found Channel",
                0,
                "channel",
            )])
        }
    }

    #[test]
    fn default_config_is_disabled_and_validation_rejects_bad_inputs() {
        let cfg = DiscoverySourcesConfig::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.interval_secs, 1800);
        let registry = SourceRegistry::new();
        assert!(validate_config(&registry, &cfg).is_ok());
        let bad = DiscoverySourcesConfig {
            interval_secs: 1,
            ..Default::default()
        };
        assert!(validate_config(&registry, &bad).is_err());
        let unknown = DiscoverySourcesConfig {
            sources: vec![DiscoverySourceEntry {
                kind: CrawlSource::from_code("not_registered"),
                provider: "x".into(),
                target: "@x".into(),
                enabled: true,
                options: Value::Null,
            }],
            ..Default::default()
        };
        assert!(validate_config(&registry, &unknown).is_err());
    }

    #[tokio::test]
    async fn keyword_cycle_records_candidates_with_provider_and_queues_typed_tasks() {
        let storage = std::sync::Arc::new(MemoryStorage::new());
        let adapter = Arc::new(FakeKeywordAdapter {
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let mut registry = SourceRegistry::new();
        registry.register(adapter.clone());
        let config = DiscoverySourcesConfig {
            enabled: true,
            seed_keywords: vec!["ai 工具".into()],
            auto_harvest: true,
            sources: vec![DiscoverySourceEntry {
                kind: CrawlSource::KeywordCollect,
                provider: "fake_engine".into(),
                target: "fake".into(),
                enabled: true,
                options: Value::Null,
            }],
            ..Default::default()
        };
        let summary = run_discovery_cycle(storage.as_ref(), &registry, &config, None)
            .await
            .unwrap();
        assert_eq!(summary.keywords, 1);
        assert_eq!(summary.adapters, 1);
        assert_eq!(summary.recorded, 1);
        assert_eq!(summary.queued, 1);
        assert_eq!(adapter.calls.load(std::sync::atomic::Ordering::SeqCst), 1);

        let links = storage.list_discovery_links(None, 10).await.unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].keyword, "ai 工具");
        assert_eq!(links[0].source, CrawlSource::KeywordCollect);
        assert_eq!(links[0].provider, "fake_engine");
        assert_eq!(links[0].harvest_state, "queued");

        let (_, task) = storage
            .claim_crawl_task_for_node("node-test", 60)
            .await
            .unwrap()
            .expect("queued crawl task");
        assert_eq!(task.target, "@found_chan");
        assert_eq!(task.source, CrawlSource::KeywordCollect);
        assert_eq!(task.meta.keyword.as_deref(), Some("ai 工具"));
        assert_eq!(task.meta.provider.as_deref(), Some("fake_engine"));
        assert_eq!(task.meta.discovery_link_id, Some(links[0].id));

        // 冷却期内不会重复跑同一关键词。
        let again = run_discovery_cycle(storage.as_ref(), &registry, &config, None)
            .await
            .unwrap();
        assert_eq!(again.keywords, 0);
        assert_eq!(adapter.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        // 手动指定关键词不受冷却影响。
        let manual = run_discovery_cycle(storage.as_ref(), &registry, &config, Some("新词"))
            .await
            .unwrap();
        assert_eq!(manual.keywords, 1);
        assert_eq!(adapter.calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn config_roundtrips_through_app_settings() {
        let storage = MemoryStorage::new();
        let mut config = DiscoverySourcesConfig {
            enabled: true,
            ..Default::default()
        };
        config.sources.push(DiscoverySourceEntry {
            kind: CrawlSource::ThirdPartyBot,
            provider: "demo_bot".into(),
            target: "@demo_bot".into(),
            enabled: true,
            options: serde_json::json!({"max_pages": 2}),
        });
        save_config(&storage, &config).await.unwrap();
        let loaded = load_config(&storage).await;
        assert_eq!(loaded, config);
    }
}
