//! 关键词搜索引擎适配器（HTTP）：配置一个 URL 模板（如 `https://searx.local/search?q={keyword}`），
//! 抓 HTML / 纯文本响应并提取公开用户名 → 统一候选。
//!
//! 由 `source_adapters.rs`（父模块）`mod source_keyword;` 挂载并转出 `pub` 项
//! （对外路径仍是 `sousou_crawler::source_adapters::KeywordSearchSource`）。

use sousou_core::{
    public_username_from_raw, CrawlSource, DiscoveryLink, DiscoveryRequest, Result, SourceAdapter,
    SousouError,
};
use std::collections::HashSet;
use std::time::Duration;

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
