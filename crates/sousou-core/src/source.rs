//! 采集来源适配器基类（D01）：现有 WebMirror / MTProto / 用户提交 / 雪球与未来第三方搜索群 / Bot 平级接入。
//! 适配器只产出候选链接（DiscoveryLink），不直接入库 / 建索引。

use crate::models::DiscoveryLink;
use crate::Result;
use async_trait::async_trait;
use std::collections::HashSet;
use std::sync::Arc;

#[async_trait]
pub trait SourceAdapter: Send + Sync {
    fn kind(&self) -> &'static str;
    /// 把一个关键词 / 种子文本转成候选链接。
    async fn discover(&self, query: &str) -> Result<Vec<DiscoveryLink>>;
}

#[derive(Default)]
pub struct SourceRegistry {
    adapters: Vec<Arc<dyn SourceAdapter>>,
}

impl SourceRegistry {
    pub fn new() -> Self {
        Self { adapters: Vec::new() }
    }
    pub fn register(&mut self, adapter: Arc<dyn SourceAdapter>) {
        self.adapters.push(adapter);
    }
    pub fn kinds(&self) -> Vec<&'static str> {
        self.adapters.iter().map(|a| a.kind()).collect()
    }
    /// 并行语义的占位：单节点按适配器顺序执行；单个适配器失败不阻断其它适配器。
    pub async fn discover(&self, query: &str) -> Vec<(String, Vec<DiscoveryLink>)> {
        let mut out = Vec::new();
        for adapter in &self.adapters {
            if let Ok(links) = adapter.discover(query).await {
                if !links.is_empty() {
                    out.push((adapter.kind().to_string(), links));
                }
            }
        }
        out
    }
}

/// 文本链接适配器：从第三方 Bot 回复 / 搜索群消息 / 导入清单提取 `@username` 或 `t.me/username`。
pub struct TextLinkSource;

#[async_trait]
impl SourceAdapter for TextLinkSource {
    fn kind(&self) -> &'static str {
        "text_links"
    }
    async fn discover(&self, query: &str) -> Result<Vec<DiscoveryLink>> {
        Ok(extract_text_links(query))
    }
}

/// 同步解析器（供异步适配器与单测复用）。
pub fn extract_text_links(query: &str) -> Vec<DiscoveryLink> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw in query.split_whitespace() {
            let cleaned = raw.trim_matches(|c: char| ",.;()[]{}<>\"'".contains(c));
            let username = if let Some(rest) = cleaned.strip_prefix("https://t.me/") {
                rest
            } else if let Some(rest) = cleaned.strip_prefix("http://t.me/") {
                rest
            } else if let Some(rest) = cleaned.strip_prefix("t.me/") {
                rest
            } else if let Some(rest) = cleaned.strip_prefix('@') {
                rest
            } else {
                continue;
            };
            let u = username.split('/').next().unwrap_or("").trim();
            if u.is_empty()
                || u.starts_with('+')
                || u.starts_with("joinchat")
                || !u.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                continue;
            }
            if seen.insert(u.to_ascii_lowercase()) {
                out.push(DiscoveryLink {
                    keyword: String::new(),
                    source: "text_links".to_string(),
                    username: u.to_string(),
                    kind: "channel".to_string(),
                    harvest_state: "pending".to_string(),
                    ..Default::default()
                });
            }
        }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_link_source_extracts_unique_public_usernames_only() {
        let links = extract_text_links(
            "看 @alpha_chan https://t.me/beta_chan t.me/beta_chan/123 t.me/+privateInvite @alpha_chan",
        );
        let names: Vec<String> = links.into_iter().map(|l| l.username).collect();
        assert_eq!(names, vec!["alpha_chan".to_string(), "beta_chan".to_string()]);
    }
}
