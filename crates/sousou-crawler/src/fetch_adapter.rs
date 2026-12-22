//! D01 抓取执行通道适配器：WebMirror / MTProto 私密邀请 / 文章抽取 / Bot 增量。
//!
//! 调度器只解析目标并决定阶段策略，“怎么取”由 FetchAdapter 负责；
//! 所有通道使用同一输入/输出契约，输出统一为领域对象（主体、Peer、内容），不直接建索引。

use crate::article::ArticleExtractor;
use crate::mtproto_pool::MtprotoAccountPool;
use crate::web_mirror::{WebMirrorCrawlOutput, WebMirrorScraper};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sousou_core::{IndexedDocument, Result, SousouError, TgPeer};
use std::sync::Arc;

/// 抓取通道身份（用于注册、路由、审计；不是业务分支）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FetchChannel {
    WebMirror,
    MtprotoInvite,
    Article,
    BotIncremental,
}

impl FetchChannel {
    pub fn code(self) -> &'static str {
        match self {
            Self::WebMirror => "web_mirror",
            Self::MtprotoInvite => "mtproto_invite",
            Self::Article => "article",
            Self::BotIncremental => "bot_incremental",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubjectFetchMode {
    FirstPage,
    History,
}

/// 一次抓取请求（统一入口）。
pub enum FetchInput {
    PublicSubject {
        username: String,
        mode: SubjectFetchMode,
        stop_at_msg_id: i64,
        seed: Option<WebMirrorCrawlOutput>,
    },
    PrivateInvite {
        hash: String,
    },
    Article {
        url: String,
        source_peer_id: i64,
        source_peer_title: String,
    },
    BotIncremental {
        document: IndexedDocument,
    },
}

impl FetchInput {
    pub fn channel(&self) -> FetchChannel {
        match self {
            Self::PublicSubject { .. } => FetchChannel::WebMirror,
            Self::PrivateInvite { .. } => FetchChannel::MtprotoInvite,
            Self::Article { .. } => FetchChannel::Article,
            Self::BotIncremental { .. } => FetchChannel::BotIncremental,
        }
    }

    pub fn public_first_page(username: impl Into<String>) -> Self {
        Self::PublicSubject {
            username: username.into(),
            mode: SubjectFetchMode::FirstPage,
            stop_at_msg_id: 0,
            seed: None,
        }
    }

    pub fn public_history(
        username: impl Into<String>,
        seed: WebMirrorCrawlOutput,
        stop_at_msg_id: i64,
    ) -> Self {
        Self::PublicSubject {
            username: username.into(),
            mode: SubjectFetchMode::History,
            stop_at_msg_id,
            seed: Some(seed),
        }
    }

    pub fn private_invite(hash: impl Into<String>) -> Self {
        Self::PrivateInvite { hash: hash.into() }
    }

    pub fn article(
        url: impl Into<String>,
        source_peer_id: i64,
        source_peer_title: impl Into<String>,
    ) -> Self {
        Self::Article {
            url: url.into(),
            source_peer_id,
            source_peer_title: source_peer_title.into(),
        }
    }

    pub fn bot_incremental(document: IndexedDocument) -> Self {
        Self::BotIncremental { document }
    }
}

/// 抓取结果：保持各通道原始领域语义，不强行压成同一结构。
#[derive(Debug)]
pub enum FetchOutput {
    Subject(WebMirrorCrawlOutput),
    Peer(TgPeer),
    Document {
        channel: FetchChannel,
        document: IndexedDocument,
    },
}

impl FetchOutput {
    pub fn channel(&self) -> FetchChannel {
        match self {
            Self::Subject(_) => FetchChannel::WebMirror,
            Self::Peer(_) => FetchChannel::MtprotoInvite,
            Self::Document { channel, .. } => *channel,
        }
    }
}

#[async_trait]
pub trait FetchAdapter: Send + Sync {
    fn channel(&self) -> FetchChannel;
    async fn fetch(&self, input: FetchInput) -> Result<FetchOutput>;
}

/// 编译期注册的抓取通道注册表；调度器只依赖这里，不直接调用具体抓取实现。
#[derive(Default)]
pub struct FetchRegistry {
    adapters: Vec<Arc<dyn FetchAdapter>>,
}

impl FetchRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, adapter: Arc<dyn FetchAdapter>) {
        let channel = adapter.channel();
        if let Some(existing) = self.adapters.iter_mut().find(|a| a.channel() == channel) {
            *existing = adapter;
        } else {
            self.adapters.push(adapter);
        }
    }

    pub fn get(&self, channel: FetchChannel) -> Option<Arc<dyn FetchAdapter>> {
        self.adapters
            .iter()
            .find(|adapter| adapter.channel() == channel)
            .cloned()
    }

    pub fn channels(&self) -> Vec<FetchChannel> {
        self.adapters.iter().map(|a| a.channel()).collect()
    }

    pub async fn fetch(&self, input: FetchInput) -> Result<FetchOutput> {
        let channel = input.channel();
        let adapter = self.get(channel).ok_or_else(|| {
            SousouError::Config(format!(
                "未注册的抓取通道适配器：{}",
                channel.code()
            ))
        })?;
        let output = adapter.fetch(input).await?;
        if output.channel() != channel {
            return Err(SousouError::Crawler(format!(
                "抓取通道 {} 返回了不匹配的结果 {}",
                channel.code(),
                output.channel().code()
            )));
        }
        Ok(output)
    }

    pub async fn fetch_subject(&self, input: FetchInput) -> Result<WebMirrorCrawlOutput> {
        match self.fetch(input).await? {
            FetchOutput::Subject(output) => Ok(output),
            _ => Err(SousouError::Crawler(
                "抓取结果不是主体首屏/历史输出".into(),
            )),
        }
    }

    pub async fn fetch_peer(&self, input: FetchInput) -> Result<TgPeer> {
        match self.fetch(input).await? {
            FetchOutput::Peer(peer) => Ok(peer),
            _ => Err(SousouError::Crawler(
                "抓取结果不是 Peer 输出".into(),
            )),
        }
    }

    pub async fn fetch_document(&self, input: FetchInput) -> Result<IndexedDocument> {
        match self.fetch(input).await? {
            FetchOutput::Document { document, .. } => Ok(document),
            _ => Err(SousouError::Crawler(
                "抓取结果不是内容文档输出".into(),
            )),
        }
    }
}

/// WebMirror：公开 @username 的首屏与历史翻页。
pub struct WebMirrorFetchAdapter {
    scraper: Arc<WebMirrorScraper>,
}

impl WebMirrorFetchAdapter {
    pub fn new(scraper: Arc<WebMirrorScraper>) -> Self {
        Self { scraper }
    }
}

#[async_trait]
impl FetchAdapter for WebMirrorFetchAdapter {
    fn channel(&self) -> FetchChannel {
        FetchChannel::WebMirror
    }

    async fn fetch(&self, input: FetchInput) -> Result<FetchOutput> {
        match input {
            FetchInput::PublicSubject {
                username,
                mode,
                stop_at_msg_id,
                seed,
            } => {
                let output = match mode {
                    SubjectFetchMode::FirstPage => {
                        self.scraper.crawl_first_page(&username).await?
                    }
                    SubjectFetchMode::History => {
                        let seed = seed.ok_or_else(|| {
                            SousouError::Config(
                                "WebMirror 历史抓取缺少首屏结果".into(),
                            )
                        })?;
                        self.scraper
                            .crawl_history(&username, seed, stop_at_msg_id)
                            .await
                    }
                };
                Ok(FetchOutput::Subject(output))
            }
            _ => Err(SousouError::Config(
                "WebMirror 适配器收到不匹配的抓取请求".into(),
            )),
        }
    }
}

/// MTProto：私密邀请链接加入并解析为 Peer。
pub struct MtprotoInviteFetchAdapter {
    pool: Arc<MtprotoAccountPool>,
}

impl MtprotoInviteFetchAdapter {
    pub fn new(pool: Arc<MtprotoAccountPool>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FetchAdapter for MtprotoInviteFetchAdapter {
    fn channel(&self) -> FetchChannel {
        FetchChannel::MtprotoInvite
    }

    async fn fetch(&self, input: FetchInput) -> Result<FetchOutput> {
        match input {
            FetchInput::PrivateInvite { hash } => {
                match self.pool.try_join_private_invite(&hash).await? {
                    Some((_account_id, peer)) => Ok(FetchOutput::Peer(peer)),
                    None => Err(SousouError::Crawler(
                        "no resident MTProto slot free".into(),
                    )),
                }
            }
            _ => Err(SousouError::Config(
                "MTProto 邀请适配器收到不匹配的抓取请求".into(),
            )),
        }
    }
}

/// 文章抽取：Telegraph 等外链正文转统一内容文档。
pub struct ArticleFetchAdapter {
    articles: Arc<ArticleExtractor>,
}

impl ArticleFetchAdapter {
    pub fn new(articles: Arc<ArticleExtractor>) -> Self {
        Self { articles }
    }
}

#[async_trait]
impl FetchAdapter for ArticleFetchAdapter {
    fn channel(&self) -> FetchChannel {
        FetchChannel::Article
    }

    async fn fetch(&self, input: FetchInput) -> Result<FetchOutput> {
        match input {
            FetchInput::Article {
                url,
                source_peer_id,
                source_peer_title,
            } => Ok(FetchOutput::Document {
                channel: FetchChannel::Article,
                document: self
                    .articles
                    .fetch_article(&url, source_peer_id, &source_peer_title)
                    .await?,
            }),
            _ => Err(SousouError::Config(
                "文章适配器收到不匹配的抓取请求".into(),
            )),
        }
    }
}

/// 组装调度器默认的抓取通道注册表。
pub fn crawler_registry(
    web_mirror: Arc<WebMirrorScraper>,
    mtproto_pool: Arc<MtprotoAccountPool>,
    articles: Arc<ArticleExtractor>,
) -> FetchRegistry {
    let mut registry = FetchRegistry::new();
    registry.register(Arc::new(WebMirrorFetchAdapter::new(web_mirror)));
    registry.register(Arc::new(MtprotoInviteFetchAdapter::new(mtproto_pool)));
    registry.register(Arc::new(ArticleFetchAdapter::new(articles)));
    registry
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use sousou_core::{DocKind, MediaMeta, PEER_STATUS_INDEXED};

    fn sample_document() -> IndexedDocument {
        IndexedDocument {
            doc_id: "msg:1:1".into(),
            doc_kind: DocKind::Post,
            peer_id: 1,
            peer_username: Some("sample".into()),
            peer_title: "Sample".into(),
            message_id: Some(1),
            url: "https://t.me/sample/1".into(),
            title: "title".into(),
            body: "body".into(),
            media_codes: Vec::new(),
            media_meta: MediaMeta::default(),
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: "G".into(),
            views: 0,
            forwards: 0,
            replies: 0,
            impressions: 0,
            clicks: 0,
            simhash: 0,
            status: PEER_STATUS_INDEXED.into(),
            gate_reason: String::new(),
            published_at: Utc::now(),
            indexed_at: Utc::now(),
        }
    }

    struct DocumentEcho;

    #[async_trait]
    impl FetchAdapter for DocumentEcho {
        fn channel(&self) -> FetchChannel {
            FetchChannel::BotIncremental
        }

        async fn fetch(&self, input: FetchInput) -> Result<FetchOutput> {
            match input {
                FetchInput::BotIncremental { document } => Ok(FetchOutput::Document {
                    channel: FetchChannel::BotIncremental,
                    document,
                }),
                _ => Err(SousouError::Config("wrong input".into())),
            }
        }
    }

    #[test]
    fn fetch_channel_codes_are_stable() {
        assert_eq!(FetchChannel::WebMirror.code(), "web_mirror");
        assert_eq!(FetchChannel::MtprotoInvite.code(), "mtproto_invite");
        assert_eq!(FetchChannel::Article.code(), "article");
        assert_eq!(FetchChannel::BotIncremental.code(), "bot_incremental");
        assert_eq!(
            FetchInput::private_invite("hash").channel(),
            FetchChannel::MtprotoInvite
        );
    }

    #[tokio::test]
    async fn registry_routes_and_validates_output_shape() {
        let mut registry = FetchRegistry::new();
        registry.register(Arc::new(DocumentEcho));
        assert_eq!(registry.channels(), vec![FetchChannel::BotIncremental]);

        let input = FetchInput::bot_incremental(sample_document());
        let document = registry.fetch_document(input).await.unwrap();
        assert_eq!(document.doc_id, "msg:1:1");

        let wrong_shape = registry
            .fetch_peer(FetchInput::bot_incremental(sample_document()))
            .await;
        assert!(wrong_shape.is_err());
    }

    #[tokio::test]
    async fn adapters_reject_mismatched_input_without_network() {
        let web = WebMirrorFetchAdapter::new(Arc::new(WebMirrorScraper::new(10)));
        assert!(web
            .fetch(FetchInput::private_invite("hash"))
            .await
            .is_err());
        assert!(web
            .fetch(FetchInput::PublicSubject {
                username: "sample".into(),
                mode: SubjectFetchMode::History,
                stop_at_msg_id: 0,
                seed: None,
            })
            .await
            .is_err());

        let article = ArticleFetchAdapter::new(Arc::new(ArticleExtractor::new()));
        assert!(article
            .fetch(FetchInput::private_invite("hash"))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn missing_channel_is_reported_explicitly() {
        let registry = FetchRegistry::new();
        let err = registry
            .fetch(FetchInput::private_invite("hash"))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("未注册的抓取通道适配器"));
    }
}
