//! D01 采集来源适配器：雪球 / 相似频道 / 关键词搜索引擎 / 第三方搜索群 / 第三方搜索 Bot。
//!
//! 适配器只产出统一候选（DiscoveryLink），不直接入库、不建索引、不影响搜索展示；
//! 第三方执行全部经 `MtprotoAccountPool` 的 executor 租约，失败释放租约并回写账号状态。
//!
//! 2026-12-27 按来源拆分（docs/code-quality-standard.md §5.3 T1：一个文件里多个可独立命名的概念）：
//! - `source_snowball`：`SnowballSource`（已抓取内容的公开用户名 → 候选）；
//! - `source_similar`：`SimilarChannelsSource`（MTProto 官方推荐 → 候选）；
//! - `source_keyword`：`KeywordSearchSource`（HTTP URL 模板 → 候选）；
//! - `source_reply_parse`：机器人回复的纯解析层（`ReplyView` / `parse_reply` 等）；
//! - `source_mtproto`：MTProto 远程搜索执行链路（发关键词 / 轮询 / 翻页）。
//!
//! 四个适配器的 `pub` 项都在下面 `pub use` 转出，**对外路径保持不变**
//! （`sousou_crawler::source_adapters::*` 不用改）。
// 注意：这里只写 `pub use`，不要再写同名私有 `use`（私有 use 会遮蔽 pub use → E0603）。

mod source_keyword;
mod source_mtproto;
mod source_reply_parse;
mod source_similar;
mod source_snowball;

pub use source_keyword::KeywordSearchSource;
pub use source_similar::SimilarChannelsSource;
pub use source_snowball::SnowballSource;

use crate::mtproto_pool::MtprotoAccountPool;
use self::source_mtproto::{remote_keyword_search, RemoteSearch};
use self::source_reply_parse::parse_target_username;
use serde::Deserialize;
use sousou_core::{
    CrawlSource, DiscoveryLink, DiscoveryRequest, Result, SourceAdapter, SousouError,
};
use std::sync::Arc;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::extract_snowball_targets;
    use super::source_reply_parse::{
        is_next_page_label, parse_reply, reply_has_result_content, ReplyButton, ReplyView,
    };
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
