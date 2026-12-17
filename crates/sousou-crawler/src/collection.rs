use crate::discovery::SnowballTarget;
use crate::scheduler::ThreeChannelCrawler;
use crate::web_mirror::deterministic_peer_id;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sousou_core::*;
use std::sync::Arc;
use tokio::sync::watch;
use tokio::time::{Duration, sleep};
use tracing::{info, warn};

pub const KIND_KEYWORD_COLLECT: &str = "keyword_collect";
pub const KIND_LINK_COLLECT: &str = "link_collect";
pub const KIND_SUBMISSION_COLLECT: &str = "submission_collect";

/// 渠道角色：listen 只被动收集关键词；active 可主动发送关键词；
/// listen_active 两者都可；fallback 仅在主动渠道不可用时兜底。
fn source_can_search(src: &CollectionSource) -> bool {
    match src.kind.as_str() {
        "search_group" => matches!(src.mode.as_str(), "active" | "listen_active"),
        "third_party_bot" => matches!(src.mode.as_str(), "active" | "fallback"),
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub struct KeywordHit {
    pub url: String,
    pub title: String,
    pub about: String,
    pub kind: String,
}

pub struct CollectionTaskOutcome {
    pub result_count: i32,
    pub payload: Value,
}

impl ThreeChannelCrawler {
    /// 解析渠道：显式 source_id 必须启用；否则按优先级挑选可主动搜索的渠道，
    /// 搜索群优先于第三方 Bot（第三方只做回退）。
    pub async fn resolve_collection_source(
        &self,
        task: &CollectionTask,
    ) -> Option<CollectionSource> {
        let sources = self.engine.storage.list_collection_sources().await.ok()?;
        if let Some(id) = task.source_id {
            return sources.into_iter().find(|s| s.id == id && s.enabled);
        }
        let mut enabled: Vec<CollectionSource> =
            sources.into_iter().filter(|s| s.enabled).collect();
        enabled.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.id.cmp(&b.id)));
        enabled
            .iter()
            .find(|s| s.kind == "search_group" && source_can_search(s))
            .or_else(|| {
                enabled
                    .iter()
                    .find(|s| s.kind == "third_party_bot" && source_can_search(s))
            })
            .or_else(|| enabled.first())
            .cloned()
    }

    /// 关键词任务统一入口：同关键词已在队列/执行中则复用，不重复发车。
    pub async fn enqueue_keyword_task(
        &self,
        keyword: &str,
        source_id: Option<i64>,
        trigger: &str,
        priority: i32,
    ) -> Result<CollectionTask> {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return Err(SousouError::Crawler("keyword cannot be empty".into()));
        }
        let needle = keyword.to_lowercase();
        for state in ["queued", "processing"] {
            let existing = self
                .engine
                .storage
                .list_collection_tasks(Some(state), Some(KIND_KEYWORD_COLLECT), None, 200)
                .await
                .unwrap_or_default();
            if let Some(found) = existing
                .into_iter()
                .find(|t| t.target.trim().to_lowercase() == needle)
            {
                return Ok(found);
            }
        }
        self.engine
            .storage
            .create_collection_task(&CollectionTask {
                kind: KIND_KEYWORD_COLLECT.to_string(),
                source_id,
                target: keyword.to_string(),
                trigger: trigger.to_string(),
                priority,
                state: "queued".to_string(),
                ..Default::default()
            })
            .await
    }

    pub async fn process_collection_task(
        &self,
        task: &CollectionTask,
    ) -> Result<CollectionTaskOutcome> {
        match task.kind.trim() {
            KIND_KEYWORD_COLLECT => self.process_keyword_collect(task).await,
            KIND_LINK_COLLECT | KIND_SUBMISSION_COLLECT => self.process_link_collect(task).await,
            other => Err(SousouError::Crawler(format!(
                "unknown collection task kind: {other}"
            ))),
        }
    }

    async fn process_keyword_collect(
        &self,
        task: &CollectionTask,
    ) -> Result<CollectionTaskOutcome> {
        let keyword = task.target.trim();
        if keyword.is_empty() {
            return Err(SousouError::Crawler(
                "keyword_collect target cannot be empty".into(),
            ));
        }
        let source = self.resolve_collection_source(task).await;
        let has_mock = task
            .payload
            .get("mock_results")
            .and_then(|v| v.as_array())
            .is_some();

        let mut payload = task.payload.clone();
        if !payload.is_object() {
            payload = json!({});
        }
        payload["keyword"] = json!(keyword);

        let hits: Vec<KeywordHit> = if has_mock {
            payload["adapter"] = json!("mock");
            let src_name = source.as_ref().map(|s| s.name.clone()).unwrap_or_default();
            payload["source_name"] = json!(src_name);
            keyword_hits_from_payload(&task.payload)
        } else {
            let Some(src) = source.as_ref() else {
                return Err(SousouError::Crawler(
                    "未配置可用的采集渠道，请到「采集管理 → 渠道配置」添加搜索群或第三方搜索 Bot"
                        .into(),
                ));
            };
            payload["source_id"] = json!(src.id);
            payload["source_name"] = json!(src.name);
            if !source_can_search(src) {
                let msg = if src.kind == "search_group" && src.mode == "listen" {
                    "被动监听渠道不执行主动搜索；请把模式改为 active/listen_active，或等待群内监听产生任务".to_string()
                } else {
                    format!("渠道模式 {} 不支持主动搜索", src.mode)
                };
                self.record_source_result(src, Err(&msg)).await;
                return Err(SousouError::Crawler(msg));
            }
            // 真实执行器接入点：按 task.trigger/priority 从协议号池取 executor 租约，
            // 向搜索群/第三方 Bot 发送关键词，解析回复按钮并递归翻页到 max_pages。
            // 当前阶段仅打通任务调度、渠道解析与 G 档入库；无真实适配器时明确失败并保留重试。
            let interactive = task.trigger == "own_search" || task.priority >= 100;
            let msg = if interactive {
                "第三方搜索执行器尚未接入（将使用 executor_reserved/executor 交互租约）".to_string()
            } else {
                "第三方搜索执行器尚未接入（将使用 executor 后台租约）".to_string()
            };
            self.record_source_result(src, Err(&msg)).await;
            return Err(SousouError::Crawler(msg));
        };

        let now = Utc::now();
        let mut peer_ids: Vec<i64> = Vec::new();
        for hit in &hits {
            let Some(peer) = peer_from_hit(hit, now) else {
                continue;
            };
            let peer_id = peer.id;
            match self.engine.ingest_peer_clue(peer).await {
                Ok(_) => peer_ids.push(peer_id),
                Err(e) => warn!("keyword clue ingest skipped {}: {e}", hit.url),
            }
        }
        if let Some(src) = source.as_ref() {
            self.record_source_result(src, Ok(now)).await;
        }
        payload["result_peer_ids"] = json!(peer_ids);
        Ok(CollectionTaskOutcome {
            result_count: peer_ids.len() as i32,
            payload,
        })
    }

    async fn process_link_collect(&self, task: &CollectionTask) -> Result<CollectionTaskOutcome> {
        let crawl = CrawlTask {
            target: task.target.trim().to_string(),
            source: format!("collection:{}", task.trigger),
            priority: task.priority,
            submitted_by: None,
        };
        let indexed = self.crawl(&crawl).await?;
        Ok(CollectionTaskOutcome {
            result_count: indexed as i32,
            payload: task.payload.clone(),
        })
    }

    async fn record_source_result(
        &self,
        source: &CollectionSource,
        result: std::result::Result<DateTime<Utc>, &str>,
    ) {
        let mut row = source.clone();
        match result {
            Ok(now) => {
                row.last_activity_at = Some(now);
                row.last_error.clear();
            }
            Err(err) => {
                row.last_activity_at = Some(Utc::now());
                row.last_error = err.chars().take(500).collect();
            }
        }
        let _ = self.engine.storage.upsert_collection_source(&row).await;
    }

    /// 统一采集任务 worker：使用租约领取 queued/过期 processing 任务（PostgreSQL 走 SKIP LOCKED）。
    pub fn spawn_collection_workers(
        self: &Arc<Self>,
        concurrency: usize,
        shutdown: watch::Receiver<bool>,
    ) {
        let configured = std::env::var("COLLECTION_WORKER_CONCURRENCY")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(concurrency)
            .clamp(1, 16);
        for worker_idx in 0..configured {
            let crawler = self.clone();
            let mut rx = shutdown.clone();
            tokio::spawn(async move {
                let owner = format!("local:{}:{}", std::process::id(), worker_idx);
                info!("Started collection task worker #{worker_idx} ({owner})");
                loop {
                    tokio::select! {
                        _ = rx.changed() => break,
                        _ = sleep(Duration::from_secs(1)) => {
                            let claimed = match crawler
                                .engine
                                .storage
                                .claim_collection_task(&[], &owner, 600)
                                .await
                            {
                                Ok(t) => t,
                                Err(e) => {
                                    warn!("collection worker #{worker_idx} claim failed: {e}");
                                    continue;
                                }
                            };
                            let Some(task) = claimed else { continue };
                            let outcome = crawler.process_collection_task(&task).await;
                            match outcome {
                                Ok(done) => {
                                    let _ = crawler
                                        .engine
                                        .storage
                                        .finish_collection_task(
                                            task.id,
                                            "done",
                                            done.result_count,
                                            "",
                                            Some(&done.payload),
                                        )
                                        .await;
                                    info!(
                                        "Collection task #{} {} done: {} results",
                                        task.id, task.kind, done.result_count
                                    );
                                    sousou_core::heartbeat::ok(
                                        "collection",
                                        format!("#{} {} ({} results)", task.id, task.kind, done.result_count),
                                    );
                                }
                                Err(e) => {
                                    let msg = e.to_string();
                                    let _ = crawler
                                        .engine
                                        .storage
                                        .finish_collection_task(task.id, "failed", 0, &msg, None)
                                        .await;
                                    warn!("Collection task #{} {} failed: {}", task.id, task.kind, msg);
                                    sousou_core::heartbeat::err("collection", format!("#{}: {msg}", task.id));
                                }
                            }
                        }
                    }
                }
            });
        }
    }
}

fn keyword_hits_from_payload(payload: &Value) -> Vec<KeywordHit> {
    let Some(items) = payload.get("mock_results").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Value::String(s) => Some(KeywordHit {
                url: s.clone(),
                title: String::new(),
                about: String::new(),
                kind: "channel".to_string(),
            }),
            Value::Object(obj) => {
                let url = obj
                    .get("url")
                    .or_else(|| obj.get("target"))
                    .or_else(|| obj.get("username"))
                    .and_then(|v| v.as_str())?
                    .to_string();
                Some(KeywordHit {
                    url,
                    title: obj
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    about: obj
                        .get("about")
                        .or_else(|| obj.get("description"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    kind: obj
                        .get("kind")
                        .and_then(|v| v.as_str())
                        .unwrap_or("channel")
                        .to_string(),
                })
            }
            _ => None,
        })
        .collect()
}

fn peer_from_hit(hit: &KeywordHit, now: DateTime<Utc>) -> Option<TgPeer> {
    let (id, username, invite_hash, fallback_title, peer_type) =
        match SnowballTarget::parse_single(&hit.url)? {
            SnowballTarget::PublicUsername(uname) => {
                let kind = match hit.kind.trim().to_ascii_lowercase().as_str() {
                    "group" | "forum" => "group",
                    "bot" => "bot",
                    _ => "channel",
                };
                (
                    deterministic_peer_id(&uname),
                    Some(uname.clone()),
                    None,
                    format!("@{uname}"),
                    kind.to_string(),
                )
            }
            SnowballTarget::PrivateInviteHash(hash) => (
                deterministic_peer_id(&format!("+{hash}")),
                None,
                Some(hash),
                "私密群组线索".to_string(),
                "group".to_string(),
            ),
            SnowballTarget::TelegraphUrl(_) => return None,
        };
    Some(TgPeer {
        id,
        username,
        invite_hash,
        peer_type,
        title: if hit.title.trim().is_empty() {
            fallback_title
        } else {
            hit.title.trim().to_string()
        },
        about: hit.about.trim().to_string(),
        member_count: 0,
        online_count: 0,
        avg_views: 0.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.2,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw: false,
        simhash: 0,
        status: "active".to_string(),
        tier: "G".to_string(),
        tier_since: Some(now),
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: now,
    })
}
