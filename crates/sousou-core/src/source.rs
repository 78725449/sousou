//! 采集来源契约（D01）：
//! - `CrawlSource`：任务/候选的来源身份（类型化，禁止再按字符串分支）
//! - `SourceAdapter` / `SourceRegistry`：候选发现适配器基类与注册表；
//!   适配器只产出统一候选 `DiscoveryLink`，不直接入库 / 建索引 / 影响搜索展示。
//!
//! 现有抓取通道（WebMirror / MTProto / 文章抽取 / Bot 增量）仍是执行层；
//! 由它们产出的雪球候选、相似频道候选，以及第三方关键词 / 搜索群 / Bot 候选
//! 都汇入同一候选池（`discovery_links`）→ 收录采集队列（`crawl_submissions`）。

use crate::adapter_health::{adapter_health_key, AdapterCallDecision, AdapterHealthPolicy};
use crate::models::DiscoveryLink;
use crate::traits::StorageRepository;
use crate::{Result, SousouError};
use async_trait::async_trait;
use chrono::Utc;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;
use url::Url;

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
    /// 入口消息实体携带的额外 URL（Telegram `text_link` 隐藏 URL、`url` 实体文本等）。
    pub entity_urls: Vec<String>,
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
    health: Option<AdapterHealthContext>,
}

struct AdapterHealthContext {
    storage: Arc<dyn StorageRepository>,
    node_id: String,
    policy: AdapterHealthPolicy,
}

impl SourceRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    /// 启用 RI-02 共享健康/熔断：生产注册表由调度器注入 storage/node/policy。
    pub fn with_health(
        mut self,
        storage: Arc<dyn StorageRepository>,
        node_id: impl Into<String>,
        policy: AdapterHealthPolicy,
    ) -> Self {
        self.health = Some(AdapterHealthContext {
            storage,
            node_id: node_id.into(),
            policy,
        });
        self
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
        let Some(health) = &self.health else {
            return adapter.discover(request).await;
        };
        let key = adapter_health_key("source", kind.code());
        let decision = health
            .storage
            .begin_adapter_call(&key, &health.node_id, &health.policy, Utc::now())
            .await?;
        if let AdapterCallDecision::Skip { retry_after } = decision {
            let suffix = retry_after
                .map(|until| format!(" retry_after={}", until.to_rfc3339()))
                .unwrap_or_default();
            return Err(SousouError::AdapterUnavailable(format!(
                "source adapter {} circuit open{}",
                kind.code(),
                suffix
            )));
        }
        let result = adapter.discover(request).await;
        let error = result.as_ref().err().map(ToString::to_string);
        let _ = health
            .storage
            .finish_adapter_call(
                &key,
                &health.node_id,
                result.is_ok(),
                error.as_deref(),
                &health.policy,
                Utc::now(),
            )
            .await;
        result
    }
    /// 依次执行已注册适配器；单个适配器失败不阻断其它适配器。
    pub async fn discover(&self, request: &DiscoveryRequest) -> Vec<(CrawlSource, Vec<DiscoveryLink>)> {
        let mut out = Vec::new();
        let kinds: Vec<CrawlSource> = self.adapters.iter().map(|a| a.kind()).collect();
        for kind in kinds {
            if let Ok(links) = self.discover_one(&kind, request).await {
                if !links.is_empty() {
                    out.push((kind, links));
                }
            }
        }
        out
    }
}

/// 文本链接适配器：从导入清单 / Bot 回复 / 搜索群消息提取 Telegram 公开用户名与私密邀请链接。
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
        Ok(extract_link_candidates(&request.query, &request.entity_urls)
            .into_iter()
            .map(|mut link| {
                link.source = CrawlSource::Import;
                link.provider = provider.clone();
                link
            })
            .collect())
    }
}

/// Telegram 候选目标的规范化形态（不是主体事实，仅用于入口去重与转任务）。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TelegramLinkTarget {
    PublicUsername(String),
    PrivateInviteHash(String),
}

impl TelegramLinkTarget {
    pub fn canonical_string(&self) -> String {
        match self {
            Self::PublicUsername(username) => format!("@{username}"),
            Self::PrivateInviteHash(hash) => format!("https://t.me/+{hash}"),
        }
    }

    /// 写入 `DiscoveryLink.username` 的规范值：公开用户名小写，邀请 hash 保留大小写并带 `+`。
    pub fn discovery_username(&self) -> String {
        match self {
            Self::PublicUsername(username) => username.clone(),
            Self::PrivateInviteHash(hash) => format!("+{hash}"),
        }
    }

    fn dedupe_key(&self) -> String {
        match self {
            Self::PublicUsername(username) => format!("u:{username}"),
            Self::PrivateInviteHash(hash) => format!("i:{hash}"),
        }
    }
}

/// 解析单条入口输入（允许裸用户名；用于 `/submit`、后台手工提交等单目标入口）。
/// 邀请 hash 区分大小写，公开用户名按 Telegram 规则归一为小写。
pub fn parse_telegram_link_target(raw: &str) -> Option<TelegramLinkTarget> {
    canonicalize_telegram_target(clean_link_token(raw), true)
}

/// 从普通文本扫描 Telegram 目标（只接受显式 `@username` / `t.me` 链接，不把英文单词当用户名）。
pub fn extract_telegram_link_targets(text: &str) -> Vec<TelegramLinkTarget> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw in collect_embedded_link_tokens(text) {
        if let Some(target) = canonicalize_telegram_target(&raw, false) {
            if seen.insert(target.dedupe_key()) {
                out.push(target);
            }
        }
    }
    out
}

/// 统一入口链接提取：明文 + 实体 URL（Telegram `text_link` 隐藏 URL / `url` 文本），
/// 规范化公开用户名与邀请链接并按目标去重。实体 URL 不局限于公开频道，私密邀请只作为候选记录，
/// 后续是否可抓仍由既有能力/权限门禁决定。
pub fn extract_link_candidates(text: &str, entity_urls: &[String]) -> Vec<DiscoveryLink> {
    let mut targets = extract_telegram_link_targets(text);
    let mut seen: HashSet<String> = targets.iter().map(TelegramLinkTarget::dedupe_key).collect();
    for raw in entity_urls {
        if let Some(target) = canonicalize_telegram_target(clean_link_token(raw), false) {
            if seen.insert(target.dedupe_key()) {
                targets.push(target);
            }
        }
    }
    targets
        .into_iter()
        .map(|target| DiscoveryLink {
            keyword: String::new(),
            source: CrawlSource::Import,
            provider: "text".to_string(),
            username: target.discovery_username(),
            kind: "channel".to_string(),
            harvest_state: "pending".to_string(),
            ..Default::default()
        })
        .collect()
}

/// 兼容既有调用：只读取明文中的公开用户名与邀请链接。
pub fn extract_text_links(query: &str) -> Vec<DiscoveryLink> {
    extract_link_candidates(query, &[])
}

/// 从一段原始 token / URL 解析公开用户名（大小写归一，拒绝私密邀请与非资源路径）。
pub fn public_username_from_raw(raw: &str) -> Option<String> {
    match parse_telegram_link_target(raw)? {
        TelegramLinkTarget::PublicUsername(username) => Some(username),
        TelegramLinkTarget::PrivateInviteHash(_) => None,
    }
}

fn clean_link_token(raw: &str) -> &str {
    raw.trim().trim_matches(|c: char| {
        matches!(
            c,
            ',' | '.' | ';' | ':' | '!' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>'
                | '"' | '\'' | '，' | '。' | '；' | '：' | '！' | '？' | '（' | '）' | '【' | '】'
                | '、'
        )
    })
}

fn is_url_delimiter(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '<' | '>' | '"' | '\'' | ',' | ';' | ')' | ']' | '}' | '，' | '。' | '；' | '：'
                | '！' | '？' | '）' | '】' | '》' | '、'
        )
}

fn collect_embedded_link_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();

    // 1) 普通空白分隔 token（含 @username / t.me / https://t.me）。
    for raw in text.split_whitespace() {
        let token = clean_link_token(raw);
        if !token.is_empty() {
            out.push(token.to_string());
        }
    }

    let lower = text.to_ascii_lowercase();
    let mut consumed: Vec<(usize, usize)> = Vec::new();

    // 2) 中文/标点紧贴的显式 http(s) URL：保留完整 host 供后续校验。
    for scheme in ["https://", "http://"] {
        let mut from = 0usize;
        while let Some(rel) = lower[from..].find(scheme) {
            let start = from + rel;
            let end = text[start..]
                .char_indices()
                .find(|(_, c)| is_url_delimiter(*c))
                .map(|(i, _)| start + i)
                .unwrap_or(text.len());
            if end > start {
                out.push(text[start..end].to_string());
                consumed.push((start, end));
            }
            from = end.max(start + scheme.len());
            if from >= lower.len() {
                break;
            }
        }
    }

    // 3) 无 scheme 的裸 t.me / telegram.me 链接，跳过已经由完整 URL 覆盖的片段。
    for needle in ["t.me/", "telegram.me/"] {
        let mut from = 0usize;
        while let Some(rel) = lower[from..].find(needle) {
            let start = from + rel;
            let inside_consumed = consumed
                .iter()
                .any(|(s, e)| start >= *s && start < *e);
            let boundary_ok = text[..start]
                .chars()
                .next_back()
                .is_none_or(|c| c.is_whitespace() || is_url_delimiter(c) || matches!(c, '(' | '[' | '{'));
            let end = text[start..]
                .char_indices()
                .find(|(_, c)| is_url_delimiter(*c))
                .map(|(i, _)| start + i)
                .unwrap_or(text.len());
            if !inside_consumed && boundary_ok && end > start {
                out.push(text[start..end].to_string());
            }
            from = end.max(start + needle.len());
            if from >= lower.len() {
                break;
            }
        }
    }

    // 4) 文本内的 @username（允许中文标点后紧跟；email 中的 @ 不当作候选）。
    let mut previous: Option<char> = None;
    for (idx, ch) in text.char_indices() {
        if ch == '@' && previous.is_none_or(|p| !p.is_ascii_alphanumeric() && p != '_') {
            let rest = &text[idx + 1..];
            let len = rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            if len > 0 {
                out.push(format!("@{}", &rest[..len]));
            }
        }
        previous = Some(ch);
    }

    out
}

fn canonicalize_telegram_target(raw: &str, allow_bare: bool) -> Option<TelegramLinkTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('@') {
        return valid_public_username(rest).map(TelegramLinkTarget::PublicUsername);
    }

    let lower = trimmed.to_ascii_lowercase();
    let looks_like_tme = lower.starts_with("t.me/")
        || lower.starts_with("www.t.me/")
        || lower.starts_with("telegram.me/")
        || lower.starts_with("www.telegram.me/")
        || lower.starts_with("//t.me/")
        || lower.starts_with("//www.t.me/")
        || lower.starts_with("//telegram.me/")
        || lower.starts_with("//www.telegram.me/");
    let looks_like_http = lower.starts_with("http://") || lower.starts_with("https://");

    if looks_like_tme || looks_like_http {
        let with_scheme = if looks_like_http {
            trimmed.to_string()
        } else if lower.starts_with("//") {
            format!("https:{trimmed}")
        } else {
            format!("https://{trimmed}")
        };
        let url = Url::parse(&with_scheme).ok()?;
        let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
        if !matches!(
            host.as_str(),
            "t.me" | "www.t.me" | "telegram.me" | "www.telegram.me"
        ) {
            return None;
        }
        let segments: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
        let idx = if segments
            .first()
            .is_some_and(|s| s.eq_ignore_ascii_case("s"))
        {
            1
        } else {
            0
        };
        let first = *segments.get(idx)?;
        if first.eq_ignore_ascii_case("joinchat") {
            let hash = *segments.get(idx + 1)?;
            return valid_invite_hash(hash)
                .then(|| TelegramLinkTarget::PrivateInviteHash(hash.to_string()));
        }
        if let Some(hash) = first.strip_prefix('+') {
            return valid_invite_hash(hash)
                .then(|| TelegramLinkTarget::PrivateInviteHash(hash.to_string()));
        }
        if is_reserved_tme_path(first) {
            return None;
        }
        return valid_public_username(first).map(TelegramLinkTarget::PublicUsername);
    }

    if allow_bare {
        return valid_public_username(trimmed).map(TelegramLinkTarget::PublicUsername);
    }
    None
}

fn valid_public_username(raw: &str) -> Option<String> {
    let username = raw.trim().to_ascii_lowercase();
    if !(4..=32).contains(&username.len())
        || !username
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        || !username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        || is_reserved_tme_path(&username)
    {
        return None;
    }
    Some(username)
}

fn valid_invite_hash(hash: &str) -> bool {
    (10..=64).contains(&hash.len())
        && hash
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_reserved_tme_path(path: &str) -> bool {
    matches!(
        path.to_ascii_lowercase().as_str(),
        "s" | "c" | "joinchat" | "addstickers" | "addemoji" | "share" | "iv" | "proxy"
            | "socks" | "setlanguage" | "login" | "boost" | "addlist"
    )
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
    fn text_link_source_extracts_public_usernames_and_invites_without_duplicates() {
        let links = extract_text_links(
            "看 @alpha_chan https://t.me/beta_chan t.me/beta_chan/123 t.me/+privateInvite123 @alpha_chan https://telegram.me/s/gamma_chan",
        );
        let names: Vec<String> = links.into_iter().map(|l| l.username).collect();
        assert_eq!(
            names,
            vec![
                "alpha_chan".to_string(),
                "beta_chan".to_string(),
                "+privateInvite123".to_string(),
                "gamma_chan".to_string()
            ]
        );
    }

    #[test]
    fn link_candidates_read_hidden_entity_urls_and_dedupe() {
        let links = extract_link_candidates(
            "看 @Alpha_Chan 和 https://t.me/Beta_Chan/123，以及 @alpha_chan",
            &[
                "https://t.me/hidden_chan".to_string(),
                "https://t.me/alpha_chan".to_string(),
                "https://t.me/+InviteHashAbCdEf12345".to_string(),
                "https://example.com/not-telegram".to_string(),
            ],
        );
        let names: Vec<String> = links.into_iter().map(|l| l.username).collect();
        assert_eq!(
            names,
            vec![
                "alpha_chan".to_string(),
                "beta_chan".to_string(),
                "hidden_chan".to_string(),
                "+InviteHashAbCdEf12345".to_string()
            ]
        );
    }

    #[test]
    fn hidden_link_anchor_without_visible_url_is_extracted() {
        let links = extract_link_candidates("点击这里", &["https://t.me/hidden_chan".to_string()]);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].username, "hidden_chan");
        assert_eq!(links[0].crawl_target(), "@hidden_chan");
    }

    #[test]
    fn invite_hash_keeps_case_when_building_crawl_target() {
        let target = parse_telegram_link_target("https://t.me/+AbCdEfGhIjKlMnOp").unwrap();
        assert_eq!(target.canonical_string(), "https://t.me/+AbCdEfGhIjKlMnOp");
        let link = extract_link_candidates("", &["t.me/joinchat/AbCdEfGhIjKl".to_string()]).remove(0);
        assert_eq!(link.username, "+AbCdEfGhIjKl");
        assert_eq!(link.crawl_target(), "https://t.me/+AbCdEfGhIjKl");
    }

    #[test]
    fn single_target_parser_keeps_bare_username_support_for_existing_submit() {
        assert_eq!(
            parse_telegram_link_target("alpha_chan"),
            Some(TelegramLinkTarget::PublicUsername("alpha_chan".to_string()))
        );
        assert_eq!(
            parse_telegram_link_target("https://t.me/+AbCdEfGhIjKlMnOp"),
            Some(TelegramLinkTarget::PrivateInviteHash(
                "AbCdEfGhIjKlMnOp".to_string()
            ))
        );
    }

    #[test]
    fn text_link_source_adapter_uses_import_kind_and_not_keyword_driven() {
        let adapter = TextLinkSource;
        assert_eq!(adapter.kind(), CrawlSource::Import);
        assert!(!adapter.keyword_driven());
    }
}
