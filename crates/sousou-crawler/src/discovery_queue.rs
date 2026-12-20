//! P3 link-only discovery queue.
//!
//! Discovered links (aggregate search results, user submissions, snowball links,
//! directory imports) are recorded as candidate rows. Harvesting their content is a
//! separate, explicit switch (`DISCOVERY_HARVEST_ENABLED`, default OFF): only when it
//! is on does a recorded link get enqueued into the crawl queue.

use sousou_core::{CrawlTask, DiscoveryLink, Result, StorageRepository};

/// Whether recorded discovery links may be turned into crawl tasks automatically.
pub fn harvest_enabled() -> bool {
    std::env::var("DISCOVERY_HARVEST_ENABLED")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

/// Record links always; when `harvest` is true, move up to `limit` pending links into
/// the crawl queue (one crawl task per link, source `discovery`).
/// Returns `(recorded_new, queued)`.
pub async fn record_and_maybe_harvest(
    storage: &dyn StorageRepository,
    links: &[DiscoveryLink],
    limit: usize,
    harvest: bool,
) -> Result<(usize, usize)> {
    let mut recorded = 0usize;
    for link in links {
        if storage.record_discovery_link(link).await? {
            recorded += 1;
        }
    }
    if !harvest {
        return Ok((recorded, 0));
    }
    let pending = storage.queue_pending_discovery_links(limit).await?;
    let mut queued = 0usize;
    for link in &pending {
        let task = CrawlTask {
            stage: "shallow".to_string(),
            target: format!("@{}", link.username.trim_start_matches('@')),
            source: "discovery".to_string(),
            priority: 10,
            submitted_by: None,
        };
        if storage.enqueue_crawl_task(task).await? {
            queued += 1;
        }
    }
    Ok((recorded, queued))
}
