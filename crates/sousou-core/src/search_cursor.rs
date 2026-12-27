//! 搜索游标配置：版本、TTL、分页快照上限与删除宽限期。

use crate::models::{RankedHit, SearchRequest};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 搜索游标契约版本。游标格式/语义变化时递增；旧版本游标显式失效并由客户端重新搜索。
pub const SEARCH_CURSOR_VERSION: u8 = 1;
/// 游标与快照包的默认保留时间（秒）。
pub const DEFAULT_SEARCH_CURSOR_TTL_SECS: u64 = 900;
/// 索引删除宽限期默认值（秒），必须严格大于游标 TTL。
pub const DEFAULT_INDEX_DELETE_GRACE_SECS: u64 = 1200;
/// 删除宽限期相对游标 TTL 的最小安全余量（秒）。
pub const DELETE_GRACE_MIN_MARGIN_SECS: u64 = 60;
/// 单节点内存中最多保留的游标快照包数量（防止高并发深分页无限增长）。
pub const DEFAULT_SEARCH_CURSOR_MAX_PACKS: usize = 64;

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

pub fn search_cursor_ttl_secs() -> u64 {
    env_u64("SEARCH_CURSOR_TTL_SECS", DEFAULT_SEARCH_CURSOR_TTL_SECS)
}

pub fn search_cursor_ttl() -> Duration {
    Duration::from_secs(search_cursor_ttl_secs())
}

/// 删除宽限期必须大于游标 TTL；若环境配置违反约束，自动抬到 TTL + 安全余量。
pub fn index_delete_grace_secs() -> u64 {
    let ttl = search_cursor_ttl_secs();
    let configured = env_u64("INDEX_DELETE_GRACE_SECS", DEFAULT_INDEX_DELETE_GRACE_SECS);
    configured.max(ttl.saturating_add(DELETE_GRACE_MIN_MARGIN_SECS))
}

pub fn index_delete_grace() -> Duration {
    Duration::from_secs(index_delete_grace_secs())
}

pub fn search_cursor_max_packs() -> usize {
    std::env::var("SEARCH_CURSOR_MAX_PACKS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(DEFAULT_SEARCH_CURSOR_MAX_PACKS)
        .clamp(1, 1024)
}

/// 游标排序键：由确定性排序的最终分数位模式 + 文档 ID 组成。
/// 它同时是上一页最后一名的栅栏（fence），用于校验游标与快照包的一致性。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchSortKey {
    pub score_bits: u64,
    pub doc_id: String,
}

impl SearchSortKey {
    pub fn from_ranked_hit(hit: &RankedHit) -> Self {
        Self {
            score_bits: hit.score.to_bits(),
            doc_id: hit.document.doc_id.clone(),
        }
    }

    pub fn matches_hit(&self, hit: &RankedHit) -> bool {
        self.score_bits == hit.score.to_bits() && self.doc_id == hit.document.doc_id
    }
}

/// 服务端保存的版本化游标记录（客户端只看到不透明 token）。
/// 每次翻页都按 `snapshot_id` 读取同一份请求级快照包，并按 `sort_key` 校验栅栏。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchCursorRecord {
    pub version: u8,
    pub snapshot_id: String,
    pub snapshot_generation: u64,
    /// 1-based 展示页码（仅用于显示与副作用判断，不参与翻页定位）。
    pub page_number: usize,
    pub page_size: usize,
    /// 上一页最后一条命中的排序键；首页为 None。
    pub sort_key: Option<SearchSortKey>,
    /// 绑定查询、筛选、排序、用户与页大小；参数不一致时拒绝复用游标。
    pub query_fingerprint: String,
}

/// 游标 token 必须带当前版本前缀，例如 `c1-0123456789abcdef`。
pub fn cursor_token_prefix(version: u8) -> String {
    format!("c{version}-")
}

pub fn is_cursor_token_format(token: &str) -> bool {
    let prefix = cursor_token_prefix(SEARCH_CURSOR_VERSION);
    token
        .strip_prefix(&prefix)
        .is_some_and(|body| body.len() == 16 && body.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// 搜索请求指纹（不依赖 hydrated 查询，便于翻页请求先校验游标再执行重活）。
pub fn cursor_query_fingerprint(req: &SearchRequest, page_size: usize) -> String {
    use sha2::{Digest, Sha256};

    #[derive(Serialize)]
    struct Fingerprint<'a> {
        raw_query: &'a str,
        category_filter: Option<crate::models::DocKind>,
        video_filter: crate::models::VideoSubFilter,
        facets: &'a std::collections::BTreeMap<String, String>,
        sort_mode: crate::models::SortMode,
        branch_filter: Option<&'a str>,
        minor_filter: bool,
        bot_profile: crate::models::BotProfileMode,
        tg_user_id: Option<i64>,
        page_size: usize,
    }

    let fp = Fingerprint {
        raw_query: req.raw_query.trim(),
        category_filter: req.category_filter,
        video_filter: req.video_filter,
        facets: &req.facets,
        sort_mode: req.sort_mode,
        branch_filter: req.branch(),
        minor_filter: req.minor_filter,
        bot_profile: req.bot_profile,
        tg_user_id: req.tg_user_id,
        page_size,
    };
    let bytes = serde_json::to_vec(&fp).unwrap_or_default();
    let digest = Sha256::digest(&bytes);
    hex::encode(&digest[..16])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SearchRequest;

    #[test]
    fn cursor_format_is_versioned_and_short_enough_for_telegram_callbacks() {
        let token = format!("c{SEARCH_CURSOR_VERSION}-0123456789abcdef");
        assert!(is_cursor_token_format(&token));
        assert!(token.len() <= 19);
        assert!(!is_cursor_token_format("c2-0123456789abcdef"));
        assert!(!is_cursor_token_format("1"));
    }

    #[test]
    fn fingerprint_is_deterministic_and_binds_query_and_filters() {
        let a = SearchRequest {
            raw_query: "量子计算".into(),
            page_size: 8,
            ..Default::default()
        };
        let b = a.clone();
        assert_eq!(
            cursor_query_fingerprint(&a, 8),
            cursor_query_fingerprint(&b, 8)
        );
        let mut c = a.clone();
        c.raw_query = "量子".into();
        assert_ne!(
            cursor_query_fingerprint(&a, 8),
            cursor_query_fingerprint(&c, 8)
        );
        assert_ne!(
            cursor_query_fingerprint(&a, 8),
            cursor_query_fingerprint(&a, 12)
        );
    }

    #[test]
    fn delete_grace_env_floor_is_strictly_larger_than_cursor_ttl() {
        assert!(index_delete_grace_secs() > search_cursor_ttl_secs());
    }
}
