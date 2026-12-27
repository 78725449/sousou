//! 相似频道来源适配器：MTProto 官方推荐（similar channels）→ 统一候选。
//!
//! 由 `source_adapters.rs`（父模块）`mod source_similar;` 挂载并转出 `pub` 项
//! （对外路径仍是 `sousou_crawler::source_adapters::SimilarChannelsSource`）。
//! 推荐数据由 `MtprotoAccountPool::fetch_similar_channel_usernames` 提供，
//! 本文件只做用户名归一化 / 去重 / 转候选。

use crate::mtproto_pool::MtprotoAccountPool;
use sousou_core::{CrawlSource, DiscoveryLink, DiscoveryRequest, Result, SourceAdapter};
use std::collections::HashSet;
use std::sync::Arc;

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
