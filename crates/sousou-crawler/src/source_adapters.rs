//! D01 采集来源适配器：雪球 / 相似频道 / 关键词搜索引擎 / 第三方搜索群 / 第三方搜索 Bot。
//!
//! 适配器只产出统一候选（DiscoveryLink），不直接入库、不建索引、不影响搜索展示；
//! 第三方执行全部经 \`MtprotoAccountPool\` 的 executor 租约，失败释放租约并回写账号状态。

use crate::discovery::{extract_snowball_targets, SnowballTarget};
use crate::mtproto_pool::MtprotoAccountPool;
use grammers_client::Client;
use grammers_client::message::{InputMessage, Message as GrammersMessage};
use grammers_client::peer::Peer as GrammersPeer;
use grammers_mtsender::InvocationError;
use grammers_session::types::{PeerId, PeerRef};
use grammers_tl_types as tl;
use regex::Regex;
use serde::Deserialize;
use sousou_core::{
    public_username_from_raw, CrawlSource, DiscoveryLink, DiscoveryRequest, Result, SourceAdapter,
    SousouError,
};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::time::{sleep, Instant as TokioInstant};
use tracing::warn;

// ---------------------------------------------------------------------------
// 雪球：把已抓取内容里解析出的公开用户名转成统一候选
// ---------------------------------------------------------------------------

pub struct SnowballSource;

impl SnowballSource {
    /// 从已解析的雪球目标生成候选（调度器 / adapter 共用同一实现）。
    pub fn links_from_targets(
        keyword: &str,
        provider: &str,
        targets: &[SnowballTarget],
        harvest_state: &str,
    ) -> Vec<DiscoveryLink> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for target in targets {
            let SnowballTarget::PublicUsername(username) = target else {
                continue;
            };
            let username = username.trim().trim_start_matches('@').to_ascii_lowercase();
            if username.is_empty() || !seen.insert(username.clone()) {
                continue;
            }
            let mut link = DiscoveryLink::candidate(
                keyword,
                CrawlSource::Snowball,
                provider,
                username,
                "",
                0,
                "channel",
            );
            link.harvest_state = harvest_state.to_string();
            out.push(link);
        }
        out
    }
}

#[async_trait::async_trait]
impl SourceAdapter for SnowballSource {
    fn kind(&self) -> CrawlSource {
        CrawlSource::Snowball
    }
    fn keyword_driven(&self) -> bool {
        false
    }
    async fn discover(&self, request: &DiscoveryRequest) -> Result<Vec<DiscoveryLink>> {
        let targets = extract_snowball_targets(&request.query);
        Ok(Self::links_from_targets(
            &request.keyword_attr(),
            &request.provider_or("content"),
            &targets,
            "pending",
        ))
    }
}

// ---------------------------------------------------------------------------
// 相似频道：MTProto 官方推荐 → 候选
// ---------------------------------------------------------------------------

pub struct SimilarChannelsSource {
    pool: Arc<MtprotoAccountPool>,
}

impl SimilarChannelsSource {
    pub fn new(pool: Arc<MtprotoAccountPool>) -> Self {
        Self { pool }
    }
}

#[async_trait::async_trait]
impl SourceAdapter for SimilarChannelsSource {
    fn kind(&self) -> CrawlSource {
        CrawlSource::SimilarChannels
    }
    fn keyword_driven(&self) -> bool {
        false
    }
    async fn discover(&self, request: &DiscoveryRequest) -> Result<Vec<DiscoveryLink>> {
        let raw = request.query.trim().trim_start_matches('@');
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        let provider = request
            .provider
            .clone()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| format!("@{raw}"));
        let names = self.pool.fetch_similar_channel_usernames(raw).await;
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for name in names {
            let username = name.trim().trim_start_matches('@').to_ascii_lowercase();
            if username.is_empty() || !seen.insert(username.clone()) {
                continue;
            }
            out.push(DiscoveryLink::candidate(
                request.keyword_attr(),
                CrawlSource::SimilarChannels,
                &provider,
                username,
                "",
                0,
                "channel",
            ));
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// 关键词搜索引擎（HTTP）：配置一个 URL 模板，如 https://searx.local/search?q={keyword}
// ---------------------------------------------------------------------------

pub struct KeywordSearchSource;

impl KeywordSearchSource {
    /// 从 HTML / 纯文本响应里提取公开用户名 → 标题。
    pub fn parse_response(body: &str) -> Vec<(String, String)> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        if let Ok(selector) = scraper::Selector::parse("a[href]") {
            let document = scraper::Html::parse_document(body);
            for anchor in document.select(&selector) {
                let Some(href) = anchor.value().attr("href") else {
                    continue;
                };
                let Some(username) = public_username_from_raw(href) else {
                    continue;
                };
                if seen.insert(username.clone()) {
                    let title: String = anchor.text().collect::<Vec<_>>().join(" ").trim().chars().take(120).collect();
                    out.push((username, title));
                }
            }
            let text = document.root_element().text().collect::<Vec<_>>().join(" ");
            for link in sousou_core::extract_text_links(&text) {
                if seen.insert(link.username.clone()) {
                    out.push((link.username, String::new()));
                }
            }
        } else {
            for link in sousou_core::extract_text_links(body) {
                if seen.insert(link.username.clone()) {
                    out.push((link.username, String::new()));
                }
            }
        }
        out
    }
}

#[async_trait::async_trait]
impl SourceAdapter for KeywordSearchSource {
    fn kind(&self) -> CrawlSource {
        CrawlSource::KeywordCollect
    }
    async fn discover(&self, request: &DiscoveryRequest) -> Result<Vec<DiscoveryLink>> {
        let keyword = request.query.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }
        let template = request
            .target
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SousouError::Config("关键词搜索引擎缺少 URL 模板".into()))?;
        if !(template.starts_with("http://") || template.starts_with("https://")) {
            return Err(SousouError::Config(
                "关键词搜索引擎 URL 模板必须以 http:// 或 https:// 开头".into(),
            ));
        }
        sousou_bootstrap::ensure_tls_provider();
        let encoded: String = url::form_urlencoded::byte_serialize(keyword.as_bytes()).collect();
        let url = template.replace("{keyword}", &encoded);
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("Mozilla/5.0 (compatible; SousouDiscovery/1.0)")
            .build()
            .map_err(|e| SousouError::Crawler(format!("构建关键词搜索 HTTP 客户端失败: {e}")))?;
        let response = client
            .get(&url)
            .send()
            .await
            .map_err(|e| SousouError::Crawler(format!("关键词搜索引擎请求失败: {e}")))?;
        if !response.status().is_success() {
            return Err(SousouError::Crawler(format!(
                "关键词搜索引擎返回 HTTP {}",
                response.status()
            )));
        }
        let body = response
            .text()
            .await
            .map_err(|e| SousouError::Crawler(format!("读取关键词搜索结果失败: {e}")))?;
        let provider = request.provider_or("web_search");
        Ok(Self::parse_response(&body)
            .into_iter()
            .map(|(username, title)| {
                DiscoveryLink::candidate(
                    keyword,
                    CrawlSource::KeywordCollect,
                    &provider,
                    username,
                    title,
                    0,
                    "channel",
                )
            })
            .collect())
    }
}

// ---------------------------------------------------------------------------
// 第三方搜索群 / 第三方搜索 Bot：MTProto executor 发关键词、解析回复链接与按钮
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
struct MtprotoSearchOptions {
    #[serde(default)]
    max_pages: Option<i32>,
    #[serde(default)]
    reply_timeout_secs: Option<i32>,
    #[serde(default)]
    send_start: Option<bool>,
    #[serde(default)]
    bound_account: Option<String>,
}

pub struct MtprotoKeywordSource {
    pool: Arc<MtprotoAccountPool>,
    kind: CrawlSource,
}

impl MtprotoKeywordSource {
    pub fn search_group(pool: Arc<MtprotoAccountPool>) -> Self {
        Self {
            pool,
            kind: CrawlSource::SearchGroup,
        }
    }
    pub fn third_party_bot(pool: Arc<MtprotoAccountPool>) -> Self {
        Self {
            pool,
            kind: CrawlSource::ThirdPartyBot,
        }
    }
}

#[async_trait::async_trait]
impl SourceAdapter for MtprotoKeywordSource {
    fn kind(&self) -> CrawlSource {
        self.kind.clone()
    }
    async fn discover(&self, request: &DiscoveryRequest) -> Result<Vec<DiscoveryLink>> {
        let keyword = request.query.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }
        let plan = self.plan_keyword_search(request)?;
        let search = self.execute_keyword_search(&plan, keyword).await?;
        Ok(keyword_search_links(
            request,
            keyword,
            &self.kind,
            &plan.target,
            search,
        ))
    }
}

/// 一次关键词搜索的已校验计划：目标用户名 + 解析后的选项。
struct KeywordSearchPlan {
    target: String,
    options: MtprotoSearchOptions,
}

impl MtprotoKeywordSource {
    /// 目标与选项解析：校验目标公开用户名 → 解析 `MtprotoSearchOptions`。
    fn plan_keyword_search(&self, request: &DiscoveryRequest) -> Result<KeywordSearchPlan> {
        let target_raw = request
            .target
            .as_deref()
            .or(request.provider.as_deref())
            .unwrap_or("");
        let target = parse_target_username(target_raw)
            .ok_or_else(|| SousouError::Config(format!("搜索来源目标不是有效公开用户名: {target_raw}")))?;
        let options: MtprotoSearchOptions = if request.options.is_object() {
            serde_json::from_value(request.options.clone()).unwrap_or_default()
        } else {
            Default::default()
        };
        Ok(KeywordSearchPlan { target, options })
    }

    /// 租约 + 远程搜索执行：取 executor 租约 → 发关键词收结果 → 回写错误并释放租约。
    async fn execute_keyword_search(
        &self,
        plan: &KeywordSearchPlan,
        keyword: &str,
    ) -> Result<RemoteSearch> {
        let lease = match plan
            .options
            .bound_account
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(account_id) => self.pool.acquire_executor_lease_for(account_id, false).await,
            None => self.pool.acquire_executor_lease(false).await,
        }
        .ok_or_else(|| {
            SousouError::Crawler(
                "没有可用的 executor 协议号（全部忙碌、冷却或限流）".to_string(),
            )
        })?;
        let account_id = lease.account_id.clone();
        let client = lease.client.clone();
        let expect_bot = self.kind == CrawlSource::ThirdPartyBot;
        let remote = remote_keyword_search(
            &client,
            &plan.target,
            expect_bot,
            keyword,
            plan.options.max_pages.unwrap_or(1),
            plan.options.reply_timeout_secs.unwrap_or(25),
            plan.options.send_start.unwrap_or(expect_bot),
        )
        .await;
        if let Err(err) = &remote
            && let Some(invocation) = &err.invocation
        {
            self.pool.handle_invocation_error(&account_id, invocation);
        }
        self.pool.release_lease(lease, remote.is_ok()).await;
        remote.map_err(|err| SousouError::Crawler(err.msg))
    }
}

/// 远程搜索结果 → 统一候选：确定 provider、截断回复预览并记日志。
fn keyword_search_links(
    request: &DiscoveryRequest,
    keyword: &str,
    kind: &CrawlSource,
    target: &str,
    search: RemoteSearch,
) -> Vec<DiscoveryLink> {
    let provider = request
        .provider
        .clone()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| format!("@{target}"));
    let preview: String = search.reply_text.chars().take(120).collect();
    tracing::debug!(
        pages = search.pages,
        reply = %preview,
        target = %format!("@{target}"),
        "mtproto keyword search finished"
    );
    search
        .hits
        .into_iter()
        .map(|hit| {
            DiscoveryLink::candidate(
                keyword,
                kind.clone(),
                &provider,
                hit.username,
                hit.title,
                0,
                "channel",
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------
// MTProto 搜索执行与回复解析（纯解析部分可单测）
// ---------------------------------------------------------------------------

struct RemoteErr {
    msg: String,
    invocation: Option<InvocationError>,
}

impl RemoteErr {
    fn invocation(stage: &str, err: InvocationError) -> Self {
        Self {
            msg: format!("{stage}: {err}"),
            invocation: Some(err),
        }
    }
    fn msg(stage: &str, detail: impl std::fmt::Display) -> Self {
        Self {
            msg: format!("{stage}: {detail}"),
            invocation: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SearchHit {
    pub username: String,
    pub title: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ReplyView {
    pub text: String,
    pub buttons: Vec<ReplyButton>,
}

#[derive(Debug, Clone)]
pub(crate) enum ReplyButton {
    Url { label: String, url: String },
    WebView { label: String, url: String },
    Callback { label: String, data: Vec<u8> },
    Other { label: String },
}

pub(crate) struct ParsedReply {
    pub hits: Vec<SearchHit>,
    pub next_callback: Option<Vec<u8>>,
}

static MENTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[\s(\[：:])@([a-zA-Z][a-zA-Z0-9_]{3,31})\b").expect("mention regex")
});

static TME_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:https?://)?(?:t\.me|telegram\.me)/(?:s/)?(?:[a-zA-Z][a-zA-Z0-9_]{3,31}|\+[a-zA-Z0-9_\-]{10,64}|joinchat/[a-zA-Z0-9_\-]{10,64})(?:\?[^\s]*)?",
    )
    .expect("tme link regex")
});

fn parse_target_username(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(username) = public_username_from_raw(trimmed) {
        return Some(username);
    }
    let clean = trimmed.trim_start_matches('@').to_ascii_lowercase();
    if clean.len() >= 4
        && clean.len() <= 32
        && clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && clean.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
    {
        Some(clean)
    } else {
        None
    }
}

fn resource_username(raw: &str, exclude_username: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('?') || raw.contains('#') {
        return None;
    }
    let username = public_username_from_raw(raw)?;
    if username.eq_ignore_ascii_case(exclude_username) {
        return None;
    }
    Some(username)
}

pub(crate) fn is_next_page_label(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    if l.is_empty()
        || l.contains("上一页")
        || l.contains("上页")
        || l.contains("prev")
        || l.contains("back")
    {
        return false;
    }
    l.contains("下一页")
        || l.contains("下页")
        || l.contains("next")
        || matches!(l.as_str(), "»" | "›" | "→" | "➡" | "➡️" | ">" | ">>" | "»»")
}

pub(crate) fn parse_reply(view: &ReplyView, exclude_username: &str) -> ParsedReply {
    let mut hits = Vec::new();
    let mut next_callback = None;
    for button in &view.buttons {
        match button {
            ReplyButton::Url { label, url } | ReplyButton::WebView { label, url } => {
                if let Some(username) = resource_username(url, exclude_username) {
                    hits.push(SearchHit {
                        username,
                        title: label.trim().to_string(),
                    });
                }
            }
            ReplyButton::Callback { label, data } => {
                if next_callback.is_none() && is_next_page_label(label) {
                    next_callback = Some(data.clone());
                }
            }
            ReplyButton::Other { .. } => {}
        }
    }
    for matched in TME_LINK_RE.find_iter(&view.text) {
        let raw = matched.as_str();
        if raw.contains('?') {
            continue;
        }
        if let Some(username) = resource_username(raw, exclude_username) {
            let line = view
                .text
                .lines()
                .find(|line| line.contains(raw))
                .unwrap_or("")
                .trim();
            hits.push(SearchHit {
                username,
                title: line.chars().take(200).collect(),
            });
        }
    }
    for caps in MENTION_RE.captures_iter(&view.text) {
        let Some(username) = caps.get(1).map(|m| m.as_str().to_ascii_lowercase()) else {
            continue;
        };
        if username.eq_ignore_ascii_case(exclude_username) {
            continue;
        }
        hits.push(SearchHit {
            username,
            title: String::new(),
        });
    }
    ParsedReply {
        hits,
        next_callback,
    }
}

fn append_hits(dst: &mut Vec<SearchHit>, seen: &mut HashSet<String>, src: Vec<SearchHit>) {
    for hit in src {
        if hit.username.is_empty() || !seen.insert(hit.username.to_lowercase()) {
            continue;
        }
        dst.push(hit);
    }
}

pub(crate) fn reply_has_result_content(view: &ReplyView, exclude_username: &str) -> bool {
    if !parse_reply(view, exclude_username).hits.is_empty() {
        return true;
    }
    view.buttons.iter().any(|button| {
        matches!(button, ReplyButton::Callback { label, .. } if is_next_page_label(label))
    })
}

pub(crate) fn reply_signature(view: &ReplyView) -> String {
    let mut parts = vec![view.text.clone()];
    for button in &view.buttons {
        match button {
            ReplyButton::Url { label, url } => {
                parts.push(label.clone());
                parts.push(url.clone());
            }
            ReplyButton::WebView { label, url } => {
                parts.push(label.clone());
                parts.push(url.clone());
            }
            ReplyButton::Callback { label, data } => {
                parts.push(label.clone());
                parts.push(format!("cb:{data:?}"));
            }
            ReplyButton::Other { label } => parts.push(label.clone()),
        }
    }
    parts.join("|")
}

fn message_view(msg: &GrammersMessage) -> ReplyView {
    let mut view = ReplyView {
        text: msg.text().to_string(),
        buttons: Vec::new(),
    };
    if let Some(tl::enums::ReplyMarkup::ReplyInlineMarkup(markup)) = msg.reply_markup() {
        for row in markup.rows {
            let tl::enums::KeyboardInlineButtonRow::Row(row) = row;
            for button in row.buttons {
                let tl::enums::KeyboardInlineButton::Button(btn) = button;
                let label = btn.text.trim().to_string();
                match btn.r#type {
                    tl::enums::InlineButtonType::Url(u) => view.buttons.push(ReplyButton::Url {
                        label,
                        url: u.url,
                    }),
                    tl::enums::InlineButtonType::WebView(w) => {
                        view.buttons.push(ReplyButton::WebView {
                            label,
                            url: w.url,
                        })
                    }
                    tl::enums::InlineButtonType::Callback(cb) => {
                        view.buttons.push(ReplyButton::Callback {
                            label,
                            data: cb.data,
                        })
                    }
                    _ => view.buttons.push(ReplyButton::Other { label }),
                }
            }
        }
    }
    view
}

fn has_result_content(msg: &GrammersMessage, exclude_username: &str) -> bool {
    reply_has_result_content(&message_view(msg), exclude_username)
}

fn message_signature(msg: &GrammersMessage) -> String {
    reply_signature(&message_view(msg))
}

struct RemoteSearch {
    hits: Vec<SearchHit>,
    pages: i32,
    reply_text: String,
}

/// 一次远程搜索的目标上下文：解析校验后的 peer 引用 + 当前账号 id。
struct ResolvedSearchTarget {
    peer_ref: PeerRef,
    me_id: PeerId,
}

/// 阶段 1：解析 `@username` → 校验目标类型（Bot / 群组）→ 取 peer 引用 → 取当前账号 id。
async fn resolve_search_target(
    client: &Client,
    target_username: &str,
    expect_bot: bool,
) -> std::result::Result<ResolvedSearchTarget, RemoteErr> {
    let resolved = client
        .resolve_username(target_username)
        .await
        .map_err(|e| RemoteErr::invocation("解析渠道目标失败", e))?
        .ok_or_else(|| RemoteErr::msg("渠道目标不存在", format!("@{target_username}")))?;
    if expect_bot {
        if !matches!(&resolved, GrammersPeer::User(u) if u.is_bot()) {
            return Err(RemoteErr::msg(
                "第三方 Bot 渠道目标不是机器人账号",
                format!("@{target_username}"),
            ));
        }
    } else if matches!(&resolved, GrammersPeer::User(_)) {
        return Err(RemoteErr::msg(
            "搜索群组渠道目标不是群组/频道",
            format!("@{target_username}"),
        ));
    }
    let peer_ref = resolved
        .to_ref()
        .await
        .map_err(|e| RemoteErr::msg("获取目标 peer 引用失败", e))?
        .ok_or_else(|| RemoteErr::msg("无法获取目标 peer 引用", format!("@{target_username}")))?;
    let me_id = client
        .get_me()
        .await
        .map_err(|e| RemoteErr::invocation("获取当前账号失败", e))?
        .id();
    Ok(ResolvedSearchTarget { peer_ref, me_id })
}

/// 阶段 2：可选发 /start → 发关键词 → 在 deadline 内轮询，挑出机器人回复消息。
async fn send_keyword_and_await_reply(
    client: &Client,
    target: &ResolvedSearchTarget,
    target_username: &str,
    expect_bot: bool,
    keyword: &str,
    timeout_secs: i32,
    send_start: bool,
) -> std::result::Result<GrammersMessage, RemoteErr> {
    let peer_ref = target.peer_ref;
    let me_id = target.me_id;
    if send_start && expect_bot {
        client
            .send_message(peer_ref, InputMessage::new().text("/start"))
            .await
            .map_err(|e| RemoteErr::invocation("发送 /start 失败", e))?;
        sleep(Duration::from_secs(1)).await;
    }

    let sent = client
        .send_message(peer_ref, InputMessage::new().text(keyword.to_string()))
        .await
        .map_err(|e| RemoteErr::invocation("发送关键词失败", e))?;
    let sent_id = sent.id();
    let timeout = timeout_secs.max(5) as u64;
    let deadline = TokioInstant::now() + Duration::from_secs(timeout);

    let reply = loop {
        let mut iter = client.iter_messages(peer_ref).limit(30);
        let mut best: Option<GrammersMessage> = None;
        let mut fallback: Option<GrammersMessage> = None;
        loop {
            let next = iter
                .next()
                .await
                .map_err(|e| RemoteErr::invocation("读取搜索结果消息失败", e))?;
            let Some(m) = next else { break };
            if m.id() <= sent_id {
                break;
            }
            if m.sender_id() == Some(me_id) {
                continue;
            }
            let sender_known = m.sender().is_some();
            let sender_is_bot = matches!(m.sender(), Some(GrammersPeer::User(u)) if u.is_bot());
            if sender_known && !sender_is_bot {
                continue;
            }
            if has_result_content(&m, target_username) {
                if best.as_ref().map(|b| m.id() < b.id()).unwrap_or(true) {
                    best = Some(m);
                }
            } else if fallback.as_ref().map(|b| m.id() < b.id()).unwrap_or(true) {
                fallback = Some(m);
            }
        }
        if let Some(m) = best {
            break m;
        }
        if TokioInstant::now() >= deadline {
            if let Some(m) = fallback {
                break m;
            }
            return Err(RemoteErr::msg(
                "等待搜索机器人回复超时",
                format!("{timeout}s"),
            ));
        }
        sleep(Duration::from_millis(600)).await;
    };
    Ok(reply)
}

/// 阶段 3：首页回复 → 结果条目，并按回复里的回调按钮翻页（受 `max_pages` 约束）。
async fn collect_search_pages(
    client: &Client,
    peer_ref: PeerRef,
    first_reply: &GrammersMessage,
    target_username: &str,
    max_pages: i32,
    timeout_secs: i32,
) -> RemoteSearch {
    let reply_text: String = first_reply.text().chars().take(500).collect();
    let mut parsed = parse_reply(&message_view(first_reply), target_username);
    let mut seen = HashSet::new();
    let mut hits = Vec::new();
    append_hits(&mut hits, &mut seen, parsed.hits);
    let mut pages = 1i32;
    let mut msg_id = first_reply.id();
    let mut signature = message_signature(first_reply);
    let mut next_callback = parsed.next_callback.take();
    let max_pages = max_pages.max(1);

    while let Some(data) = next_callback.take() {
        if pages >= max_pages {
            break;
        }
        let req = tl::functions::messages::GetBotCallbackAnswer {
            game: false,
            peer: tl::enums::InputPeer::from(&peer_ref),
            msg_id,
            data: Some(data),
            password: None,
        };
        if let Err(e) = client.invoke(&req).await {
            warn!("翻页按钮点击失败（停止在第 {pages} 页）: {e}");
            break;
        }
        let Some(updated) = wait_for_next_page(
            client,
            peer_ref,
            msg_id,
            &signature,
            timeout_secs,
            target_username,
        )
        .await
        else {
            break;
        };
        let page_parsed = parse_reply(&message_view(&updated), target_username);
        append_hits(&mut hits, &mut seen, page_parsed.hits);
        signature = message_signature(&updated);
        msg_id = updated.id();
        next_callback = page_parsed.next_callback;
        pages += 1;
    }

    RemoteSearch {
        hits,
        pages,
        reply_text,
    }
}

async fn remote_keyword_search(
    client: &Client,
    target_username: &str,
    expect_bot: bool,
    keyword: &str,
    max_pages: i32,
    timeout_secs: i32,
    send_start: bool,
) -> std::result::Result<RemoteSearch, RemoteErr> {
    let target = resolve_search_target(client, target_username, expect_bot).await?;
    let reply = send_keyword_and_await_reply(
        client,
        &target,
        target_username,
        expect_bot,
        keyword,
        timeout_secs,
        send_start,
    )
    .await?;
    Ok(collect_search_pages(
        client,
        target.peer_ref,
        &reply,
        target_username,
        max_pages,
        timeout_secs,
    )
    .await)
}

async fn wait_for_next_page(
    client: &Client,
    peer_ref: PeerRef,
    msg_id: i32,
    old_signature: &str,
    timeout_secs: i32,
    target_username: &str,
) -> Option<GrammersMessage> {
    let timeout = timeout_secs.max(5) as u64;
    let deadline = TokioInstant::now() + Duration::from_secs(timeout);
    let mut round = 0u32;
    loop {
        sleep(Duration::from_millis(500)).await;
        round += 1;
        if let Ok(rows) = client.get_messages_by_id(peer_ref, &[msg_id]).await
            && let Some(Some(m)) = rows.first()
            && message_signature(m) != old_signature
        {
            return Some(m.clone());
        }
        if round.is_multiple_of(2) {
            let mut iter = client.iter_messages(peer_ref).limit(6);
            while let Ok(Some(m)) = iter.next().await {
                if m.id() <= msg_id {
                    break;
                }
                let sender_ok =
                    matches!(m.sender(), Some(GrammersPeer::User(u)) if u.is_bot())
                        || m.sender().is_none();
                if sender_ok && has_result_content(&m, target_username) {
                    return Some(m);
                }
            }
        }
        if TokioInstant::now() >= deadline {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::CrawlSource;

    #[test]
    fn snowball_adapter_only_emits_public_candidates() {
        let targets = extract_snowball_targets(
            "看 @Alpha_Chan 与 https://t.me/beta_chan 还有 https://t.me/+privateInviteHash123456",
        );
        let links = SnowballSource::links_from_targets("kw", "@upstream", &targets, "pending");
        let mut names: Vec<String> = links.iter().map(|l| l.username.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["alpha_chan".to_string(), "beta_chan".to_string()]);
        assert!(links.iter().all(|l| l.source == CrawlSource::Snowball));
        assert!(links.iter().all(|l| l.provider == "@upstream"));
    }

    #[test]
    fn reply_parser_reads_url_buttons_text_links_and_next_callback() {
        let view = ReplyView {
            text: "结果：@alpha_chan https://t.me/beta_chan/123".into(),
            buttons: vec![
                ReplyButton::Url {
                    label: "频道 A".into(),
                    url: "https://t.me/gamma_chan".into(),
                },
                ReplyButton::WebView {
                    label: "频道 B".into(),
                    url: "https://t.me/delta_chan".into(),
                },
                ReplyButton::Callback {
                    label: "下一页".into(),
                    data: vec![1, 2, 3],
                },
                ReplyButton::Url {
                    label: "自己".into(),
                    url: "https://t.me/target_self".into(),
                },
            ],
        };
        let parsed = parse_reply(&view, "target_self");
        let names: Vec<String> = parsed.hits.iter().map(|h| h.username.clone()).collect();
        assert_eq!(
            names,
            vec![
                "gamma_chan".to_string(),
                "delta_chan".to_string(),
                "beta_chan".to_string(),
                "alpha_chan".to_string(),
            ]
        );
        assert_eq!(parsed.next_callback, Some(vec![1, 2, 3]));
        assert!(reply_has_result_content(&view, "target_self"));
        assert!(!reply_has_result_content(&ReplyView::default(), "x"));
    }

    #[test]
    fn next_page_label_rules() {
        assert!(is_next_page_label("下一页"));
        assert!(is_next_page_label("Next »"));
        assert!(!is_next_page_label("上一页"));
        assert!(!is_next_page_label("返回"));
    }

    #[test]
    fn html_parser_extracts_only_public_telegram_links() {
        let html = r#"<html><body>
            <a href="https://t.me/alpha_chan">Alpha</a>
            <a href="https://t.me/beta_chan/12">Beta</a>
            <a href="https://t.me/+privateInviteHash123456">Private</a>
            <a href="https://example.com/not-telegram">Other</a>
            <a href="https://t.me/alpha_chan">Dup</a>
        </body></html>"#;
        let out = KeywordSearchSource::parse_response(html);
        let names: Vec<String> = out.into_iter().map(|(u, _)| u).collect();
        assert_eq!(names, vec!["alpha_chan".to_string(), "beta_chan".to_string()]);
    }

    #[test]
    fn target_username_accepts_bare_and_link_forms() {
        assert_eq!(parse_target_username("@Demo_Bot").as_deref(), Some("demo_bot"));
        assert_eq!(parse_target_username("demo_bot").as_deref(), Some("demo_bot"));
        assert_eq!(
            parse_target_username("https://t.me/Demo_Bot").as_deref(),
            Some("demo_bot")
        );
        assert!(parse_target_username("not a username").is_none());
    }

    #[tokio::test]
    async fn keyword_search_adapter_fetches_template_and_returns_candidates() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = "<a href=\"https://t.me/alpha_chan\">Alpha</a><a href=\"https://t.me/beta_chan\">Beta</a>";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        let req = DiscoveryRequest::keyword("ai 工具")
            .with_provider("mock_engine")
            .with_target(format!("http://{addr}/search?q={{keyword}}"));
        let links = KeywordSearchSource.discover(&req).await.unwrap();
        let names: Vec<String> = links.iter().map(|l| l.username.clone()).collect();
        assert_eq!(names, vec!["alpha_chan".to_string(), "beta_chan".to_string()]);
        assert!(links.iter().all(|l| l.source == CrawlSource::KeywordCollect));
        assert!(links.iter().all(|l| l.keyword == "ai 工具"));
        assert!(links.iter().all(|l| l.provider == "mock_engine"));
    }
}
