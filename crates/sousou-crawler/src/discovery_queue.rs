//! P3 / D01 候选池（discovery_links）：适配器只产出候选，采集由统一队列接管。
//!
//! - 记录候选总是执行（按 keyword/source/username 去重，保留 provider 与来源类型）；
//! - 是否把 pending 候选转成 crawl_submissions 采集任务由显式开关/配置决定；
//! - 转任务时保留来源身份（CrawlSource）与元数据（keyword / provider / link_id），
//!   不再统一改写成 "discovery" 而丢失来源。

use sousou_core::{DiscoveryLink, Result, StorageRepository};

/// Whether recorded discovery links may be turned into crawl tasks automatically.
pub fn harvest_enabled() -> bool {
    std::env::var("DISCOVERY_HARVEST_ENABLED")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

/// 只记录候选（不转任务）；返回新增候选行数。
pub async fn record_links(
    storage: &dyn StorageRepository,
    links: &[DiscoveryLink],
) -> Result<usize> {
    let mut recorded = 0usize;
    for link in links {
        if storage.record_discovery_link(link).await? {
            recorded += 1;
        }
    }
    Ok(recorded)
}

/// 记录候选；当 `harvest` 为 true 时，把最多 `limit` 条 pending 候选转入采集队列。
/// 返回 `(新增候选数, 入队任务数)`。
pub async fn record_and_maybe_harvest(
    storage: &dyn StorageRepository,
    links: &[DiscoveryLink],
    limit: usize,
    harvest: bool,
) -> Result<(usize, usize)> {
    let recorded = record_links(storage, links).await?;
    if !harvest {
        return Ok((recorded, 0));
    }
    let pending = storage.queue_pending_discovery_links(limit).await?;
    let mut queued = 0usize;
    for link in &pending {
        if storage.enqueue_crawl_task(link.to_crawl_task(10)).await? {
            queued += 1;
        }
    }
    Ok((recorded, queued))
}
