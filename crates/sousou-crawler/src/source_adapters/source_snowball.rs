//! 雪球来源适配器：把已抓取内容里解析出的公开用户名转成统一候选（`DiscoveryLink`）。
//!
//! 由 `source_adapters.rs`（父模块）`mod source_snowball;` 挂载并转出 `pub` 项
//! （对外路径仍是 `sousou_crawler::source_adapters::SnowballSource`）。
//! 只产出候选，不直接入库、不建索引、不影响搜索展示。

use crate::discovery::{extract_snowball_targets, SnowballTarget};
use sousou_core::{CrawlSource, DiscoveryLink, DiscoveryRequest, Result, SourceAdapter};
use std::collections::HashSet;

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
