//! D01 数据源配置模型（`app_settings.discovery_sources`）：
//! - 配置结构 `DiscoverySourcesConfig` / `DiscoverySourceEntry`
//! - 读写与校验（`load_config` / `save_config` / `validate_config`）
//!
//! 调度逻辑（关键词轮巡、冷却、候选入队）见 `discovery_sources.rs`。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sousou_core::{CrawlSource, Result, SourceRegistry, SousouError, StorageRepository};

pub const DISCOVERY_SOURCES_KEY: &str = "discovery_sources";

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
