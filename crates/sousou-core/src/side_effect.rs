//! 搜索副作用的同步 / 延迟分类、持久化批处理与可观测执行器（E02）。
//!
//! 轻量副作用（曝光计数）在请求内带超时同步执行；重型副作用（流量事件、搜索日志、
//! 热词分类投票）进入 `bot_jobs` 的共享持久化队列，由独立 worker 领取、重试并落库。
//! 模板/事件均复用现有事实表，不另建事件流。

use crate::error::{Result, SousouError};
use crate::keyword::normalize_keyword;
use crate::models::{BotJob, HotKeywordMeta, RankedAdSlot, RankedHit, SearchRequest, SponsoredSlot};
use crate::traffic::TrafficEvent;
use crate::traits::StorageRepository;
use async_trait::async_trait;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// 复用 `bot_jobs` 持久化队列时使用的保留消费端标识（真实 Bot 不会领取）。
pub const SIDE_EFFECT_QUEUE_BOT: &str = "__sousou_side_effects__";
pub const SIDE_EFFECT_JOB_KIND: &str = "search_side_effect";
pub const SIDE_EFFECT_MAX_ATTEMPTS: i32 = 3;

/// 副作用执行边界：请求内同步执行，或写入持久化队列延后执行。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideEffectClass {
    Sync,
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideEffectKind {
    RecordImpressions,
    TrafficEvents,
    SearchLog,
    HotKeywordCategory,
}

impl SideEffectKind {
    pub fn class(self) -> SideEffectClass {
        match self {
            Self::RecordImpressions | Self::SearchLog => SideEffectClass::Sync,
            Self::TrafficEvents | Self::HotKeywordCategory => SideEffectClass::Deferred,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RecordImpressions => "record_impressions",
            Self::TrafficEvents => "traffic_events",
            Self::SearchLog => "search_log",
            Self::HotKeywordCategory => "hot_keyword_category",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SideEffectOutcome {
    pub ranked_ads: Vec<RankedAdSlot>,
    pub sync_failures: usize,
    pub deferred_queued: bool,
    pub deferred_failures: usize,
}

/// 副作用端口的一次调用参数（§5.3 T4：参数多到要数第几个 → 收成一个 request struct）。
pub struct SideEffectRequest<'a> {
    pub storage: &'a dyn StorageRepository,
    pub req: &'a SearchRequest,
    pub page: usize,
    pub page_hits: &'a [RankedHit],
    pub top_ad: Option<&'a SponsoredSlot>,
    pub button_sponsor: Option<&'a SponsoredSlot>,
    pub precomputed_ranked_ads: Option<&'a [RankedAdSlot]>,
    pub total_candidates: usize,
    pub latency_ms: u64,
}

/// SideEffect 端口：搜索管线只通过该端口提交副作用，不关心同步 / 延迟存储细节。
#[async_trait]
pub trait SideEffectPort: Send + Sync {
    async fn emit(&self, input: &SideEffectRequest<'_>) -> SideEffectOutcome;
}

/// 热词分类投票所需的最小快照（请求内不读库，worker 延后聚合）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HotKeywordVote {
    pub keyword: String,
    pub peer_ids: Vec<i64>,
    pub nsfw_peer_ids: Vec<i64>,
}

/// 一个请求生成的重型副作用批次，序列化后作为 `bot_jobs.payload` 持久化。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SearchSideEffectBatch {
    #[serde(default)]
    pub hot_keyword: Option<HotKeywordVote>,
    #[serde(default)]
    pub events: Vec<TrafficEvent>,
}

impl SearchSideEffectBatch {
    pub fn is_empty(&self) -> bool {
        self.hot_keyword.is_none() && self.events.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SideEffectDrainOutcome {
    pub processed: usize,
    pub retried: usize,
    pub failed: usize,
}

/// 入队重型副作用（通过 `bot_jobs` 共享持久化队列，唯一约束/租约/重试复用既有实现）。
pub async fn enqueue_side_effect_batch(
    storage: &dyn StorageRepository,
    batch: &SearchSideEffectBatch,
) -> Result<BotJob> {
    if batch.is_empty() {
        return Err(SousouError::Storage(
            "cannot enqueue an empty side effect batch".into(),
        ));
    }
    let payload = serde_json::to_value(batch)
        .map_err(|e| SousouError::Storage(format!("serialize side effect batch failed: {e}")))?;
    let job = BotJob {
        bot_username: SIDE_EFFECT_QUEUE_BOT.to_string(),
        chat_id: 0,
        job_kind: SIDE_EFFECT_JOB_KIND.to_string(),
        payload,
        run_at: Utc::now(),
        ..Default::default()
    };
    storage.enqueue_bot_job(&job).await
}

/// worker 执行一个批次：先热词分类投票，再流量事件，最后搜索日志；任一步失败由队列重试。
pub async fn process_side_effect_batch(
    storage: &dyn StorageRepository,
    batch: &SearchSideEffectBatch,
) -> Result<()> {
    if let Some(vote) = &batch.hot_keyword {
        apply_hot_keyword_vote(storage, vote).await?;
    }
    if !batch.events.is_empty() {
        storage.record_traffic_events(&batch.events).await?;
    }
    Ok(())
}

async fn apply_hot_keyword_vote(storage: &dyn StorageRepository, vote: &HotKeywordVote) -> Result<()> {
    let keyword = vote.keyword.trim();
    if keyword.is_empty() || vote.peer_ids.is_empty() {
        return Ok(());
    }
    let cat_by_peer = storage.peer_hot_categories(&vote.peer_ids).await.unwrap_or_default();
    let adult_cat_id = storage
        .list_hot_categories()
        .await
        .ok()
        .and_then(|cats| cats.into_iter().find(|c| c.name == "成人内容").map(|c| c.id));
    let nsfw: HashSet<i64> = vote.nsfw_peer_ids.iter().copied().collect();
    let mut votes: HashMap<i64, usize> = HashMap::new();
    for peer_id in &vote.peer_ids {
        let category = cat_by_peer
            .get(peer_id)
            .and_then(|v| *v)
            .or_else(|| if nsfw.contains(peer_id) { adult_cat_id } else { None });
        if let Some(id) = category {
            *votes.entry(id).or_insert(0) += 1;
        }
    }
    let category_id = votes
        .iter()
        .max_by_key(|(id, count)| (**count, std::cmp::Reverse(**id)))
        .map(|(id, _)| *id);
    let existing = storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let lower = normalize_keyword(keyword);
    if let Some(current) = existing
        .iter()
        .find(|m| normalize_keyword(&m.keyword) == lower)
    {
        if current.category_id != category_id {
            let mut meta = current.clone();
            meta.category_id = category_id;
            storage.upsert_hot_keyword_meta(&meta).await?;
        }
    } else if let Some(cat_id) = category_id {
        storage
            .upsert_hot_keyword_meta(&HotKeywordMeta {
                keyword: keyword.to_string(),
                category_id: Some(cat_id),
                enabled: true,
                sort: 0,
            })
            .await?;
    }
    Ok(())
}

/// 消费到期副作用批次。独立租约消费者，不阻塞搜索请求；失败最多重试 3 次并保留错误。
pub async fn process_due_side_effect_jobs(
    storage: &dyn StorageRepository,
    owner: &str,
    limit: usize,
) -> Result<SideEffectDrainOutcome> {
    let jobs = storage
        .claim_due_bot_jobs(SIDE_EFFECT_QUEUE_BOT, owner, limit.max(1), 60)
        .await?;
    let mut outcome = SideEffectDrainOutcome::default();
    for job in jobs {
        let result = match serde_json::from_value::<SearchSideEffectBatch>(job.payload.clone()) {
            Ok(batch) => process_side_effect_batch(storage, &batch).await,
            Err(e) => Err(SousouError::Storage(format!(
                "invalid side effect payload: {e}"
            ))),
        };
        match result {
            Ok(()) => {
                let _ = storage.finish_bot_job(job.id, owner, "done", "").await;
                outcome.processed += 1;
            }
            Err(e) => {
                let msg = e.to_string();
                if job.attempts < SIDE_EFFECT_MAX_ATTEMPTS {
                    // 先保留错误再排下一次重试（retry_bot_job 只改状态/run_at，不清除 last_error）。
                    let _ = storage.finish_bot_job(job.id, owner, "queued", &msg).await;
                    let delay = 5 * job.attempts.max(1) as i64;
                    let _ = storage.retry_bot_job(job.id, owner, delay).await;
                    outcome.retried += 1;
                } else {
                    let _ = storage.finish_bot_job(job.id, owner, "failed", &msg).await;
                    outcome.failed += 1;
                }
            }
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_classes_are_explicit() {
        assert_eq!(
            SideEffectKind::RecordImpressions.class(),
            SideEffectClass::Sync
        );
        assert_eq!(SideEffectKind::SearchLog.class(), SideEffectClass::Sync);
        for kind in [
            SideEffectKind::TrafficEvents,
            SideEffectKind::HotKeywordCategory,
        ] {
            assert_eq!(kind.class(), SideEffectClass::Deferred, "{kind:?}");
        }
    }

    #[test]
    fn empty_batch_detection_covers_all_sections() {
        let mut batch = SearchSideEffectBatch::default();
        assert!(batch.is_empty());
        batch.events.push(TrafficEvent {
            event_type: "served".into(),
            ..Default::default()
        });
        assert!(!batch.is_empty());
        let mut batch = SearchSideEffectBatch::default();
        batch.hot_keyword = Some(HotKeywordVote {
            keyword: "rust".into(),
            peer_ids: vec![],
            nsfw_peer_ids: vec![],
        });
        assert!(!batch.is_empty());
    }
}
