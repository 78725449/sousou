//! 采集来源契约（D01）：
//! - `CrawlSource`：任务/候选的来源身份（类型化，禁止再按字符串分支）
//! - `SourceAdapter` / `SourceRegistry`：候选发现适配器基类与注册表；
//!   适配器只产出统一候选 `DiscoveryLink`，不直接入库 / 建索引 / 影响搜索展示。
//!
//! 现有抓取通道（WebMirror / MTProto / 文章抽取 / Bot 增量）仍是执行层；
//! 由它们产出的雪球候选、相似频道候选，以及第三方关键词 / 搜索群 / Bot 候选
//! 都汇入同一候选池（`discovery_links`）→ 收录采集队列（`crawl_submissions`）。

use crate::models::DiscoveryLink;
use crate::{Result, SousouError};
use async_trait::async_trait;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

/// 采集来源 / 候选来源类型。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CrawlSource {
    /// 后台手动立即抓取（可信）
    Admin,
    /// 用户通过 Bot / MiniApp 提交收录
    UserSubmit,
    /// 群主/频道主在群内或 MiniApp 提交
    OwnerSubmit,
    /// 人工审核通过后触发的全量采集
    HumanApproved,
    /// 第三方搜索引擎关键词采集
    KeywordCollect,
    /// 第三方搜索群执行关键词搜索
    SearchGroup,
    /// 第三方搜索 Bot 执行关键词搜索
    ThirdPartyBot,
    /// TG 官方相似频道推荐
    SimilarChannels,
    /// 已抓取内容（帖子 / 简介 / 按钮）中的滚雪球链接
    Snowball,
    /// 频道换用户名后的别名归一
    Alias,
    /// 候选池通用采集（历史/人工 discovery 队列）
    Discovery,
    /// 种子清单导入（tgstat 等）
    Seed,
    /// 文本 / 文件导入的公开链接
    Import,
    /// 后台手工录入
    Manual,
    /// 历史数据或外部扩展来源（保留原字符串，不丢来源）
    Other(String),
}

impl Default for CrawlSource {
    fn default() -> Self {
        Self::Discovery
    }
}

impl CrawlSource {
    pub fn from_code(raw: &str) -> Self {
        let trimmed = raw.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "admin" => Self::Admin,
            "user_submit" => Self::UserSubmit,
            "owner_submit" => Self::OwnerSubmit,
            "human_approved" => Self::HumanApproved,
            "keyword_collect" | "keyword_search" => Self::KeywordCollect,
            "search_group" => Self::SearchGroup,
            "third_party_bot" => Self::ThirdPartyBot,
            "similar_channels" => Self::SimilarChannels,
            "snowball" | "snowball_message" => Self::Snowball,
            "alias" => Self::Alias,
            "discovery" => Self::Discovery,
            "seed" => Self::Seed,
            "import" => Self::Import,
            "manual" => Self::Manual,
            "" => Self::Other(String::new()),
            _ => Self::Other(trimmed.to_string()),
        }
    }

    pub fn code(&self) -> &str {
        match self {
            Self::Admin => "admin",
            Self::UserSubmit => "user_submit",
            Self::OwnerSubmit => "owner_submit",
            Self::HumanApproved => "human_approved",
            Self::KeywordCollect => "keyword_collect",
            Self::SearchGroup => "search_group",
            Self::ThirdPartyBot => "third_party_bot",
            Self::SimilarChannels => "similar_channels",
            Self::Snowball => "snowball_message",
            Self::Alias => "alias",
            Self::Discovery => "discovery",
            Self::Seed => "seed",
            Self::Import => "import",
            Self::Manual => "manual",
            Self::Other(raw) => raw.as_str(),
        }
    }

    /// 是否“有人明确要求采集这个目标”：可越过自动发现的小频道门槛。
    pub fn is_explicit(&self) -> bool {
        matches!(
            self,
            Self::Admin | Self::UserSubmit | Self::OwnerSubmit | Self::HumanApproved
        )
    }

    /// 是否属于候选发现类来源（写入 discovery_links 的统一候选池）。
    pub fn is_discovery(&self) -> bool {
        matches!(
            self,
            Self::KeywordCollect
                | Self::SearchGroup
                | Self::ThirdPartyBot
                | Self::SimilarChannels
                | Self::Snowball
                | Self::Alias
                | Self::Discovery
                | Self::Seed
                | Self::Import
                | Self::Manual
        )
    }

    /// 后台“来源”列 / 采集队列展示用中文名。
    pub fn label(&self) -> &str {
        match self {
            Self::Admin => "后台",
            Self::UserSubmit => "用户提交",
            Self::OwnerSubmit => "群主提交",
            Self::HumanApproved => "人工通过",
            Self::KeywordCollect => "关键词采集",
            Self::SearchGroup => "搜索群",
            Self::ThirdPartyBot => "第三方 Bot",
            Self::SimilarChannels => "相似频道",
            Self::Snowball => "雪球",
            Self::Alias => "别名",
            Self::Discovery => "候选池",
            Self::Seed => "种子导入",
            Self::Import => "文本导入",
            Self::Manual => "手工录入",
            Self::Other(raw) => raw.as_str(),
        }
    }
}

impl fmt::Display for CrawlSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl Serialize for CrawlSource {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.code())
    }
}
impl<'de> Deserialize<'de> for CrawlSource {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_code(&raw))
    }
}
impl From<&str> for CrawlSource {
    fn from(value: &str) -> Self {
        Self::from_code(value)
    }
}
impl From<String> for CrawlSource {
    fn from(value: String) -> Self {
        Self::from_code(&value)
    }
}
impl PartialEq<str> for CrawlSource {
    fn eq(&self, other: &str) -> bool {
        self.code().eq_ignore_ascii_case(other)
    }
}
impl PartialEq<&str> for CrawlSource {
    fn eq(&self, other: &&str) -> bool {
        self.code().eq_ignore_ascii_case(other)
    }
}
impl PartialEq<String> for CrawlSource {
    fn eq(&self, other: &String) -> bool {
        self.code().eq_ignore_ascii_case(other)
    }
}

/// 采集任务来源元数据（跟 CrawlTask 持久化到 crawl_submissions.meta）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CrawlMeta {
    /// 关键词采集 / 第三方搜索结果对应的关键词
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyword: Option<String>,
    /// 具体采集渠道标识（搜索 Bot / 搜索群 / 搜索引擎名 / 相似来源频道）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// 来源候选记录 id（discovery_links.id）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovery_link_id: Option<i64>,
}

/// 一次候选发现请求。
#[derive(Debug, Clone, Default)]
pub struct DiscoveryRequest {
    /// 关键词（关键词采集）或待解析文本 / 种子用户名（由适配器解释）
    pub query: String,
    /// 归因关键词（文本类适配器为空）
    pub keyword: Option<String>,
    /// 渠道展示名 / 执行来源（搜索 Bot、搜索群、搜索引擎名）
    pub provider: Option<String>,
    /// 适配器目标（@username 或 URL 模板）
    pub target: Option<String>,
    /// 适配器专属选项（max_pages / reply_timeout_secs / send_start / bound_account …）
    pub options: serde_json::Value,
}

impl DiscoveryRequest {
    pub fn keyword(query: impl Into<String>) -> Self {
        let query = query.into();
        Self {
            keyword: Some(query.clone()),
            query,
            ..Default::default()
        }
    }
    pub fn with_provider(mut self, provider: impl Into<String>) -> Self {
        self.provider = Some(provider.into());
        self
    }
    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }
    pub fn with_options(mut self, options: serde_json::Value) -> Self {
        self.options = options;
        self
    }
    pub fn keyword_attr(&self) -> String {
        self.keyword.clone().unwrap_or_default()
    }
    pub fn provider_or(&self, fallback: &str) -> String {
        self.provider
            .clone()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| fallback.to_string())
    }
}

#[async_trait]
pub trait SourceAdapter: Send + Sync {
    fn kind(&self) -> CrawlSource;
    /// 是否接受“关键词”作为输入（关键词采集调度只跑这类适配器）。
    fn keyword_driven(&self) -> bool {
        true
    }
    /// 产出一批统一候选链接；不直接入库、不建索引、不做搜索时聚合。
    async fn discover(&self, request: &DiscoveryRequest) -> Result<Vec<DiscoveryLink>>;
}

#[derive(Default)]
pub struct SourceRegistry {
    adapters: Vec<Arc<dyn SourceAdapter>>,
}

impl SourceRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register(&mut self, adapter: Arc<dyn SourceAdapter>) {
        self.adapters.push(adapter);
    }
    pub fn kinds(&self) -> Vec<CrawlSource> {
        self.adapters.iter().map(|a| a.kind()).collect()
    }
    pub fn keyword_kinds(&self) -> Vec<CrawlSource> {
        self.adapters
            .iter()
            .filter(|a| a.keyword_driven())
            .map(|a| a.kind())
            .collect()
    }
    pub fn get(&self, kind: &CrawlSource) -> Option<Arc<dyn SourceAdapter>> {
        self.adapters
            .iter()
            .find(|a| a.kind().code().eq_ignore_ascii_case(kind.code()))
            .cloned()
    }
    pub async fn discover_one(
        &self,
        kind: &CrawlSource,
        request: &DiscoveryRequest,
    ) -> Result<Vec<DiscoveryLink>> {
        let adapter = self.get(kind).ok_or_else(|| {
            SousouError::Config(format!(
                "未注册的采集来源适配器：{}",
                kind.code()
            ))
        })?;
        adapter.discover(request).await
    }
    /// 依次执行已注册适配器；单个适配器失败不阻断其它适配器。
    pub async fn discover(&self, request: &DiscoveryRequest) -> Vec<(CrawlSource, Vec<DiscoveryLink>)> {
        let mut out = Vec::new();
        for adapter in &self.adapters {
            if let Ok(links) = adapter.discover(request).await {
                if !links.is_empty() {
                    out.push((adapter.kind(), links));
                }
            }
        }
        out
    }
}

/// 文本链接适配器：从导入清单 / Bot 回复 / 搜索群消息提取公开用户名（t.me / @username）。
pub struct TextLinkSource;

#[async_trait]
impl SourceAdapter for TextLinkSource {
    fn kind(&self) -> CrawlSource {
        CrawlSource::Import
    }
    fn keyword_driven(&self) -> bool {
        false
    }
    async fn discover(&self, request: &DiscoveryRequest) -> Result<Vec<DiscoveryLink>> {
        let provider = request.provider_or("text");
        Ok(extract_text_links(&request.query)
            .into_iter()
            .map(|mut link| {
                link.source = CrawlSource::Import;
                link.provider = provider.clone();
                link
            })
            .collect())
    }
}

/// 同步解析器（供异步适配器与单测复用）：只提取公开用户名，不解析私密邀请 / 机器人链接。
pub fn extract_text_links(query: &str) -> Vec<DiscoveryLink> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw in query.split_whitespace() {
        let Some(username) = public_username_from_raw(raw) else {
            continue;
        };
        if seen.insert(username.clone()) {
            out.push(DiscoveryLink {
                keyword: String::new(),
                source: CrawlSource::Import,
                provider: "text".to_string(),
                username,
                kind: "channel".to_string(),
                harvest_state: "pending".to_string(),
                ..Default::default()
            });
        }
    }
    out
}

/// 从一段原始 token / URL 解析公开用户名（大小写归一，拒绝私密邀请与非资源路径）。
pub fn public_username_from_raw(raw: &str) -> Option<String> {
    let cleaned = raw.trim_matches(|c: char| {
        matches!(
            c,
            ',' | '.' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '"' | '\''
        )
    });
    let lower = cleaned.to_ascii_lowercase();
    let rest = if let Some(pos) = lower.find("t.me/") {
        &cleaned[pos + 5..]
    } else if let Some(pos) = lower.find("telegram.me/") {
        &cleaned[pos + 12..]
    } else if let Some(rest) = cleaned.strip_prefix('@') {
        rest
    } else {
        return None;
    };
    let rest = rest
        .strip_prefix("s/")
        .or_else(|| rest.strip_prefix("S/"))
        .unwrap_or(rest);
    let u = rest
        .split(|c| c == '/' || c == '?' || c == '#')
        .next()
        .unwrap_or("")
        .trim();
    if u.is_empty()
        || u.starts_with('+')
        || u.len() < 4
        || u.len() > 32
        || u.eq_ignore_ascii_case("joinchat")
        || !u.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || !u.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    Some(u.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crawl_source_roundtrip_and_explicit_boundary() {
        assert_eq!(CrawlSource::from_code("admin"), CrawlSource::Admin);
        assert!(CrawlSource::UserSubmit.is_explicit());
        assert!(!CrawlSource::KeywordCollect.is_explicit());
        assert_eq!(CrawlSource::ThirdPartyBot.code(), "third_party_bot");
        assert_eq!(CrawlSource::from_code("tgstat").code(), "tgstat");
        let json = serde_json::to_string(&CrawlSource::SearchGroup).unwrap();
        assert_eq!(json, "\"search_group\"");
        let parsed: CrawlSource = serde_json::from_str("\"third_party_bot\"").unwrap();
        assert_eq!(parsed, CrawlSource::ThirdPartyBot);
    }

    #[test]
    fn text_link_source_extracts_unique_public_usernames_only() {
        let links = extract_text_links(
            "看 @alpha_chan https://t.me/beta_chan t.me/beta_chan/123 t.me/+privateInvite @alpha_chan https://telegram.me/s/gamma_chan",
        );
        let names: Vec<String> = links.into_iter().map(|l| l.username).collect();
        assert_eq!(
            names,
            vec![
                "alpha_chan".to_string(),
                "beta_chan".to_string(),
                "gamma_chan".to_string()
            ]
        );
    }

    #[test]
    fn text_link_source_adapter_uses_import_kind_and_not_keyword_driven() {
        let adapter = TextLinkSource;
        assert_eq!(adapter.kind(), CrawlSource::Import);
        assert!(!adapter.keyword_driven());
    }
}
