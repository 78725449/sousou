use crate::discovery::SnowballTarget;
use crate::scheduler::ThreeChannelCrawler;
use crate::web_mirror::deterministic_peer_id;
use chrono::{DateTime, Utc};
use grammers_client::Client;
use grammers_client::message::{InputMessage, Message};
use grammers_client::peer::Peer;
use grammers_mtsender::InvocationError;
use grammers_session::types::PeerRef;
use grammers_tl_types as tl;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sousou_core::*;
use std::collections::HashSet;
use std::sync::{Arc, LazyLock};
use tokio::sync::watch;
use tokio::time::{Duration, Instant as TokioInstant, sleep};
use tracing::{info, warn};

pub const KIND_KEYWORD_COLLECT: &str = "keyword_collect";
pub const KIND_LINK_COLLECT: &str = "link_collect";
pub const KIND_SUBMISSION_COLLECT: &str = "submission_collect";
pub const COLLECTION_SWITCHES_KEY: &str = "collection_switches";

static TME_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:https?://)?(?:t\.me|telegram\.me)/(?:s/)?(?:[a-zA-Z][a-zA-Z0-9_]{3,31}|\+[a-zA-Z0-9_\-]{10,64}|joinchat/[a-zA-Z0-9_\-]{10,64})(?:\?[^\s]*)?").expect("tme link regex")
});

fn switch_true() -> bool {
    true
}

/// 搜索/采集开关（app_settings.collection_switches）。
/// 聚合搜索默认开启；顺路采集默认关闭（只有打开时才把 G 档链接交给 link_collect）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CollectionSwitches {
    #[serde(default = "switch_true")]
    pub federation_search_enabled: bool,
    #[serde(default)]
    pub harvest_enabled: bool,
}

impl Default for CollectionSwitches {
    fn default() -> Self {
        Self {
            federation_search_enabled: true,
            harvest_enabled: false,
        }
    }
}

pub async fn load_collection_switches(storage: &dyn StorageRepository) -> CollectionSwitches {
    let stored = storage
        .get_setting(COLLECTION_SWITCHES_KEY)
        .await
        .ok()
        .flatten();
    let switches = stored
        .and_then(|v| serde_json::from_value::<CollectionSwitches>(v).ok())
        .unwrap_or_default();
    switches
}

/// 保留旧调用点；开关读取改为直接读存储，避免多实例/测试之间共享全局缓存。
pub async fn collection_switches_cached(storage: &dyn StorageRepository) -> CollectionSwitches {
    load_collection_switches(storage).await
}

pub async fn save_collection_switches(
    storage: &dyn StorageRepository,
    switches: &CollectionSwitches,
) -> Result<CollectionSwitches> {
    let value = serde_json::to_value(switches).map_err(|e| SousouError::Storage(e.to_string()))?;
    storage.put_setting(COLLECTION_SWITCHES_KEY, &value).await?;
    Ok(switches.clone())
}

/// 渠道角色：listen 只被动收集关键词；active 可主动发送关键词；
/// listen_active 两者都可；fallback 仅在主动渠道不可用时兜底。
pub fn source_can_search(src: &CollectionSource) -> bool {
    match src.kind.as_str() {
        "search_group" => matches!(src.mode.as_str(), "active" | "listen_active"),
        "third_party_bot" => matches!(src.mode.as_str(), "active" | "fallback"),
        _ => false,
    }
}

/// 只负责入队/去重，不依赖 ThreeChannelCrawler；监听任务与搜索入口共用。
pub async fn enqueue_keyword_task_storage(
    storage: &dyn StorageRepository,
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
        let existing = storage
            .list_collection_tasks(Some(state), Some(KIND_KEYWORD_COLLECT), None, 200)
            .await
            .unwrap_or_default();
        if let Some(found) = existing
            .into_iter()
            .find(|t| t.target.trim().to_lowercase() == needle)
        {
            if found.state == "queued" && priority > found.priority {
                if let Ok(Some(boosted)) = storage
                    .boost_collection_task(found.id, trigger, priority)
                    .await
                {
                    return Ok(boosted);
                }
            }
            return Ok(found);
        }
    }
    storage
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

pub async fn enqueue_link_collect_task_storage(
    storage: &dyn StorageRepository,
    target: &str,
    source_id: Option<i64>,
    trigger: &str,
    priority: i32,
    parent_task_id: Option<i64>,
) -> Result<Option<CollectionTask>> {
    let target = target.trim();
    if target.is_empty() {
        return Ok(None);
    }
    let needle = target.to_lowercase();
    for state in ["queued", "processing"] {
        let existing = storage
            .list_collection_tasks(Some(state), Some(KIND_LINK_COLLECT), None, 200)
            .await
            .unwrap_or_default();
        if existing
            .iter()
            .any(|t| t.target.trim().to_lowercase() == needle)
        {
            return Ok(None);
        }
    }
    let task = storage
        .create_collection_task(&CollectionTask {
            kind: KIND_LINK_COLLECT.to_string(),
            source_id,
            target: target.to_string(),
            trigger: trigger.to_string(),
            priority,
            state: "queued".to_string(),
            payload: json!({ "parent_task_id": parent_task_id }),
            parent_task_id,
            ..Default::default()
        })
        .await?;
    Ok(Some(task))
}

/// 用户前台搜索入口（Bot / MiniApp）触发聚合采集：
/// 仅当聚合搜索开关开启、存在可主动搜索渠道、且至少一个健康 executor 账号时，
/// 才创建一个交互优先级（1000）关键词任务；不阻塞搜索响应。
pub async fn trigger_own_search(
    storage: &dyn StorageRepository,
    query: &str,
) -> Result<Option<CollectionTask>> {
    trigger_own_search_for_task(storage, query, None).await
}

/// 与 `trigger_own_search` 相同，但把派生采集任务关联回用户搜索任务台账。
pub async fn trigger_own_search_for_task(
    storage: &dyn StorageRepository,
    query: &str,
    search_task_id: Option<i64>,
) -> Result<Option<CollectionTask>> {
    let keyword = query.trim();
    if keyword.is_empty() || keyword.starts_with('/') || keyword.len() > 100 {
        return Ok(None);
    }
    let switches = collection_switches_cached(storage).await;
    if !switches.federation_search_enabled {
        return Ok(None);
    }
    let sources = storage.list_collection_sources().await.unwrap_or_default();
    if !sources.iter().any(|s| s.enabled && source_can_search(s)) {
        return Ok(None);
    }
    let accounts = storage.list_crawler_accounts().await.unwrap_or_default();
    let has_executor = accounts.iter().any(|a| {
        a.status == "healthy"
            && a.roles.iter().any(|r| {
                matches!(
                    r.trim().to_ascii_lowercase().as_str(),
                    "executor" | "executor_reserved"
                )
            })
    });
    if !has_executor {
        return Ok(None);
    }
    let task = enqueue_keyword_task_storage(storage, keyword, None, "own_search", 1000).await?;
    if let Some(stid) = search_task_id {
        let _ = storage.set_collection_task_search_task(task.id, stid).await;
    }
    Ok(Some(task))
}

/// 用户首屏搜索的统一聚合入口（Bot / MiniApp 共用，唯一实现）：
/// - 聚合搜索开关关闭 → 记录 aggregation_state=disabled，不请求外部；
/// - 无可主动搜索渠道 / 无健康 executor → not_needed；
/// - 否则创建/复用交互优先级关键词任务、关联搜索任务台账，返回 collection_task id。
pub async fn start_search_aggregation(
    storage: &dyn StorageRepository,
    keyword: &str,
    search_task_id: Option<i64>,
) -> Option<i64> {
    let keyword = keyword.trim();
    if keyword.is_empty() || keyword.starts_with('/') || keyword.len() > 100 {
        return None;
    }
    let switches = collection_switches_cached(storage).await;
    if !switches.federation_search_enabled {
        if let Some(id) = search_task_id {
            let _ = storage
                .link_search_task_collection(id, None, "disabled")
                .await;
        }
        return None;
    }
    match trigger_own_search_for_task(storage, keyword, search_task_id).await {
        Ok(Some(ct)) => {
            if let Some(id) = search_task_id {
                let _ = storage
                    .link_search_task_collection(id, Some(ct.id), "queued")
                    .await;
            }
            Some(ct.id)
        }
        _ => {
            if let Some(id) = search_task_id {
                let _ = storage
                    .link_search_task_collection(id, None, "not_needed")
                    .await;
            }
            None
        }
    }
}

/// 首屏不足一页时的等待上限（秒）；可用 AGGREGATION_WAIT_SECS 调整，默认 12s。
pub fn aggregation_wait_timeout() -> Duration {
    let secs = std::env::var("AGGREGATION_WAIT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(12)
        .clamp(1, 30);
    Duration::from_secs(secs)
}

/// 等待关键词采集任务结束（queued 重试中继续等待，直到 done/failed 或超时）。
/// 返回 done | failed | timeout | missing；超时不视为失败（任务仍在后台执行）。
pub async fn wait_for_keyword_task(
    storage: &dyn StorageRepository,
    task_id: i64,
    timeout: Duration,
) -> &'static str {
    let deadline = TokioInstant::now() + timeout;
    loop {
        match storage.get_collection_task(task_id).await {
            Ok(Some(t)) if t.state == "done" => return "done",
            Ok(Some(t)) if t.state == "failed" => return "failed",
            Ok(None) => return "missing",
            _ => {}
        }
        if TokioInstant::now() >= deadline {
            return "timeout";
        }
        sleep(Duration::from_millis(200)).await;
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
        enqueue_keyword_task_storage(
            self.engine.storage.as_ref(),
            keyword,
            source_id,
            trigger,
            priority,
        )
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
        let mut source_recorded = false;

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
            let target_username = match SnowballTarget::parse_single(&src.target) {
                Some(SnowballTarget::PublicUsername(uname)) => uname,
                _ => {
                    let msg = "渠道目标需为公开 @username 或 https://t.me/username".to_string();
                    self.record_source_result(src, Err(&msg)).await;
                    return Err(SousouError::Crawler(msg));
                }
            };
            let interactive = task.trigger == "own_search" || task.priority >= 100;
            let min_gap = (60.0 / src.rate_limit_per_min.max(1) as f64).ceil() as i64;
            if let Some(last) = src.last_activity_at {
                let elapsed = (Utc::now() - last).num_seconds();
                if elapsed < min_gap {
                    let wait = (min_gap - elapsed).max(0) as u64;
                    if wait > 0 {
                        sleep(Duration::from_secs(wait.min(60))).await;
                    }
                }
            }
            let lease = match src
                .bound_account
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(account_id) => self
                    .mtproto_pool
                    .acquire_executor_lease_for(account_id, interactive),
                None => self.mtproto_pool.acquire_executor_lease(interactive),
            };
            let Some(lease) = lease else {
                let msg = if interactive {
                    "没有可用的 executor / executor_reserved 协议号（全部忙碌、冷却或限流）"
                        .to_string()
                } else {
                    "没有可用的 executor 协议号（全部忙碌、冷却或限流）".to_string()
                };
                self.record_source_result(src, Err(&msg)).await;
                return Err(SousouError::Crawler(msg));
            };
            let account_id = lease.account_id.clone();
            let client = lease.client.clone();
            let send_start = task
                .payload
                .get("send_start")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let remote = remote_keyword_search(
                &client,
                &target_username,
                &src.kind,
                keyword,
                src.max_pages,
                src.reply_timeout_secs,
                send_start,
            )
            .await;
            self.mtproto_pool.release_lease(lease, remote.is_ok()).await;
            match remote {
                Ok(search) => {
                    payload["adapter"] = json!("mtproto");
                    payload["pages"] = json!(search.pages);
                    payload["reply_text"] = json!(search.reply_text);
                    payload["account_id"] = json!(account_id);
                    self.record_source_result(src, Ok(Utc::now())).await;
                    source_recorded = true;
                    search.hits
                }
                Err(e) => {
                    if let Some(inv) = &e.invocation {
                        self.mtproto_pool.handle_invocation_error(&account_id, inv);
                    }
                    self.record_source_result(src, Err(&e.msg)).await;
                    return Err(SousouError::Crawler(e.msg));
                }
            }
        };

        let now = Utc::now();
        let mut peer_ids: Vec<i64> = Vec::new();
        let mut clue_targets: Vec<String> = Vec::new();
        for hit in &hits {
            let Some(peer) = peer_from_hit(hit, now) else {
                continue;
            };
            let peer_id = peer.id;
            let follow_target = peer.username.as_ref().map(|u| format!("@{u}")).or_else(|| {
                peer.invite_hash
                    .as_ref()
                    .map(|h| format!("https://t.me/+{h}"))
            });
            match self.engine.ingest_peer_clue(peer).await {
                Ok(is_clue) => {
                    peer_ids.push(peer_id);
                    if is_clue {
                        if let Some(target) = follow_target {
                            clue_targets.push(target);
                        }
                    }
                }
                Err(e) => warn!("keyword clue ingest skipped {}: {e}", hit.url),
            }
        }
        if !source_recorded {
            if let Some(src) = source.as_ref() {
                self.record_source_result(src, Ok(now)).await;
            }
        }

        let switches = collection_switches_cached(self.engine.storage.as_ref()).await;
        let mut harvest_enqueued = 0usize;
        if switches.harvest_enabled {
            let link_source_id = task.source_id.or_else(|| source.as_ref().map(|s| s.id));
            for target in clue_targets {
                match enqueue_link_collect_task_storage(
                    self.engine.storage.as_ref(),
                    &target,
                    link_source_id,
                    "harvest",
                    20,
                    Some(task.id),
                )
                .await
                {
                    Ok(Some(_)) => harvest_enqueued += 1,
                    Ok(None) => {}
                    Err(e) => warn!("could not enqueue harvest task for {target}: {e}"),
                }
            }
            if harvest_enqueued > 0 {
                payload["harvest_enqueued"] = json!(harvest_enqueued);
            }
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
                                    // 第三方关键词任务失败自动重试一次；仍失败才落 failed（前台回退自有结果）。
                                    // 配置类错误（无渠道/模式不支持）重试无意义，直接失败。
                                    let config_error = msg.contains("未配置可用的采集渠道")
                                        || msg.contains("被动监听渠道不执行主动搜索")
                                        || msg.contains("渠道模式");
                                    if task.kind == KIND_KEYWORD_COLLECT && task.attempts <= 1 && !config_error {
                                        let _ = crawler.engine.storage.retry_collection_task(task.id).await;
                                        warn!(
                                            "Collection task #{} {} failed (attempt {}), requeued once: {}",
                                            task.id, task.kind, task.attempts, msg
                                        );
                                    } else {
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
                }
            });
        }
    }
}

struct RemoteErr {
    msg: String,
    invocation: Option<InvocationError>,
}

impl RemoteErr {
    fn invocation(stage: &str, err: InvocationError) -> Self {
        Self {
            msg: format!("{stage}: {err}"),
            invocation: Some(err),
        }
    }

    fn msg(stage: &str, detail: impl std::fmt::Display) -> Self {
        Self {
            msg: format!("{stage}: {detail}"),
            invocation: None,
        }
    }
}

struct RemoteSearchResult {
    hits: Vec<KeywordHit>,
    pages: i32,
    reply_text: String,
}

struct ParsedReply {
    hits: Vec<KeywordHit>,
    next_callback: Option<Vec<u8>>,
}

async fn remote_keyword_search(
    client: &Client,
    target_username: &str,
    source_kind: &str,
    keyword: &str,
    max_pages: i32,
    timeout_secs: i32,
    send_start: bool,
) -> std::result::Result<RemoteSearchResult, RemoteErr> {
    let resolved = client
        .resolve_username(target_username)
        .await
        .map_err(|e| RemoteErr::invocation("解析渠道目标失败", e))?
        .ok_or_else(|| RemoteErr::msg("渠道目标不存在", format!("@{target_username}")))?;
    if source_kind == "third_party_bot" {
        if !matches!(&resolved, Peer::User(u) if u.is_bot()) {
            return Err(RemoteErr::msg(
                "第三方 Bot 渠道目标不是机器人账号",
                format!("@{target_username}"),
            ));
        }
    } else if matches!(&resolved, Peer::User(_)) {
        return Err(RemoteErr::msg(
            "搜索群组渠道目标不是群组/频道",
            format!("@{target_username}"),
        ));
    }
    let peer_ref = resolved
        .to_ref()
        .await
        .map_err(|e| RemoteErr::msg("获取目标 peer 引用失败", e))?
        .ok_or_else(|| RemoteErr::msg("无法获取目标 peer 引用", format!("@{target_username}")))?;
    let me_id = client
        .get_me()
        .await
        .map_err(|e| RemoteErr::invocation("获取当前账号失败", e))?
        .id();

    if send_start && source_kind == "third_party_bot" {
        client
            .send_message(peer_ref, InputMessage::new().text("/start"))
            .await
            .map_err(|e| RemoteErr::invocation("发送 /start 失败", e))?;
        sleep(Duration::from_secs(1)).await;
    }

    let sent = client
        .send_message(peer_ref, InputMessage::new().text(keyword.to_string()))
        .await
        .map_err(|e| RemoteErr::invocation("发送关键词失败", e))?;
    let sent_id = sent.id();
    let timeout = timeout_secs.max(5) as u64;
    let deadline = TokioInstant::now() + Duration::from_secs(timeout);

    let reply = loop {
        let mut iter = client.iter_messages(peer_ref).limit(30);
        let mut best: Option<Message> = None;
        let mut fallback: Option<Message> = None;
        loop {
            let next = iter
                .next()
                .await
                .map_err(|e| RemoteErr::invocation("读取搜索结果消息失败", e))?;
            let Some(m) = next else { break };
            if m.id() <= sent_id {
                break;
            }
            if m.sender_id() == Some(me_id) {
                continue;
            }
            let sender_known = m.sender().is_some();
            let sender_is_bot = matches!(m.sender(), Some(Peer::User(u)) if u.is_bot());
            if sender_known && !sender_is_bot {
                continue;
            }
            if has_result_content(&m, target_username) {
                if best.as_ref().map(|b| m.id() < b.id()).unwrap_or(true) {
                    best = Some(m);
                }
            } else if fallback.as_ref().map(|b| m.id() < b.id()).unwrap_or(true) {
                fallback = Some(m);
            }
        }
        if let Some(m) = best {
            break m;
        }
        if TokioInstant::now() >= deadline {
            if let Some(m) = fallback {
                break m;
            }
            return Err(RemoteErr::msg(
                "等待搜索机器人回复超时",
                format!("{timeout}s"),
            ));
        }
        sleep(Duration::from_millis(600)).await;
    };

    let reply_text: String = reply.text().chars().take(500).collect();
    let mut parsed = parse_search_message(&reply, target_username);
    let mut seen = HashSet::new();
    let mut hits = Vec::new();
    append_hits(&mut hits, &mut seen, parsed.hits);
    let mut pages = 1i32;
    let mut msg_id = reply.id();
    let mut signature = message_signature(&reply);
    let mut next_callback = parsed.next_callback.take();
    let max_pages = max_pages.max(1);

    while let Some(data) = next_callback.take() {
        if pages >= max_pages {
            break;
        }
        let req = tl::functions::messages::GetBotCallbackAnswer {
            game: false,
            peer: tl::enums::InputPeer::from(&peer_ref),
            msg_id,
            data: Some(data),
            password: None,
        };
        if let Err(e) = client.invoke(&req).await {
            warn!("翻页按钮点击失败（停止在第 {pages} 页）: {e}");
            break;
        }
        let Some(updated) = wait_for_next_page(
            client,
            peer_ref,
            msg_id,
            &signature,
            timeout_secs,
            target_username,
        )
        .await
        else {
            break;
        };
        let page_parsed = parse_search_message(&updated, target_username);
        append_hits(&mut hits, &mut seen, page_parsed.hits);
        signature = message_signature(&updated);
        msg_id = updated.id();
        next_callback = page_parsed.next_callback;
        pages += 1;
    }

    Ok(RemoteSearchResult {
        hits,
        pages,
        reply_text,
    })
}

async fn wait_for_next_page(
    client: &Client,
    peer_ref: PeerRef,
    msg_id: i32,
    old_signature: &str,
    timeout_secs: i32,
    target_username: &str,
) -> Option<Message> {
    let timeout = timeout_secs.max(5) as u64;
    let deadline = TokioInstant::now() + Duration::from_secs(timeout);
    let mut round = 0u32;
    loop {
        sleep(Duration::from_millis(500)).await;
        round += 1;
        if let Ok(rows) = client.get_messages_by_id(peer_ref, &[msg_id]).await {
            if let Some(Some(m)) = rows.first() {
                if message_signature(m) != old_signature {
                    return Some(m.clone());
                }
            }
        }
        if round % 2 == 0 {
            let mut iter = client.iter_messages(peer_ref).limit(6);
            while let Ok(Some(m)) = iter.next().await {
                if m.id() <= msg_id {
                    break;
                }
                let sender_ok =
                    matches!(m.sender(), Some(Peer::User(u)) if u.is_bot()) || m.sender().is_none();
                if sender_ok && has_result_content(&m, target_username) {
                    return Some(m);
                }
            }
        }
        if TokioInstant::now() >= deadline {
            return None;
        }
    }
}

fn append_hits(dst: &mut Vec<KeywordHit>, seen: &mut HashSet<String>, src: Vec<KeywordHit>) {
    for hit in src {
        let key = SnowballTarget::parse_single(&hit.url)
            .map(|t| t.canonical_string().to_lowercase())
            .unwrap_or_else(|| hit.url.trim().to_lowercase());
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        dst.push(hit);
    }
}

fn parse_search_message(msg: &Message, exclude_username: &str) -> ParsedReply {
    let mut hits = Vec::new();
    let mut next_callback = None;
    let text = msg.text();
    if let Some(tl::enums::ReplyMarkup::ReplyInlineMarkup(markup)) = msg.reply_markup() {
        for row in markup.rows {
            let tl::enums::KeyboardInlineButtonRow::Row(row) = row;
            for button in row.buttons {
                let tl::enums::KeyboardInlineButton::Button(btn) = button;
                let label = btn.text.trim().to_string();
                match btn.r#type {
                    tl::enums::InlineButtonType::Url(u) => {
                        if let Some(url) = resource_url(&u.url, exclude_username) {
                            hits.push(KeywordHit {
                                url,
                                title: label,
                                about: String::new(),
                                kind: "channel".to_string(),
                            });
                        }
                    }
                    tl::enums::InlineButtonType::WebView(w) => {
                        if let Some(url) = resource_url(&w.url, exclude_username) {
                            hits.push(KeywordHit {
                                url,
                                title: label,
                                about: String::new(),
                                kind: "channel".to_string(),
                            });
                        }
                    }
                    tl::enums::InlineButtonType::Callback(cb) => {
                        if next_callback.is_none() && is_next_page_label(&label) {
                            next_callback = Some(cb.data);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // Reply text may also carry t.me links directly.
    for m in TME_LINK_RE.find_iter(text) {
        let raw = m.as_str();
        if raw.contains('?') {
            continue;
        }
        if let Some(url) = resource_url(raw, exclude_username) {
            let line = text
                .lines()
                .find(|line| line.contains(raw))
                .unwrap_or("")
                .trim();
            let about: String = line.chars().take(200).collect();
            hits.push(KeywordHit {
                url,
                title: String::new(),
                about,
                kind: "channel".to_string(),
            });
        }
    }
    ParsedReply {
        hits,
        next_callback,
    }
}

fn resource_url(raw: &str, exclude_username: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('?') || raw.contains('#') {
        return None;
    }
    match SnowballTarget::parse_single(raw)? {
        SnowballTarget::PublicUsername(uname) => {
            if uname.eq_ignore_ascii_case(exclude_username) {
                return None;
            }
            Some(format!("https://t.me/{uname}"))
        }
        SnowballTarget::PrivateInviteHash(hash) => Some(format!("https://t.me/+{hash}")),
        SnowballTarget::TelegraphUrl(_) => None,
    }
}

fn is_next_page_label(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    if l.is_empty()
        || l.contains("上一页")
        || l.contains("上页")
        || l.contains("prev")
        || l.contains("back")
    {
        return false;
    }
    l.contains("下一页")
        || l.contains("下页")
        || l.contains("next")
        || matches!(l.as_str(), "»" | "›" | "→" | "➡" | "➡️" | ">" | ">>" | "»»")
}

fn has_result_content(msg: &Message, exclude_username: &str) -> bool {
    if !parse_search_message(msg, exclude_username).hits.is_empty() {
        return true;
    }
    if let Some(tl::enums::ReplyMarkup::ReplyInlineMarkup(markup)) = msg.reply_markup() {
        for row in markup.rows {
            let tl::enums::KeyboardInlineButtonRow::Row(row) = row;
            for button in row.buttons {
                let tl::enums::KeyboardInlineButton::Button(btn) = button;
                if matches!(btn.r#type, tl::enums::InlineButtonType::Callback(_))
                    && is_next_page_label(&btn.text)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn message_signature(msg: &Message) -> String {
    let mut parts = vec![msg.text().to_string()];
    if let Some(tl::enums::ReplyMarkup::ReplyInlineMarkup(markup)) = msg.reply_markup() {
        for row in markup.rows {
            let tl::enums::KeyboardInlineButtonRow::Row(row) = row;
            for button in row.buttons {
                let tl::enums::KeyboardInlineButton::Button(btn) = button;
                parts.push(btn.text);
                match btn.r#type {
                    tl::enums::InlineButtonType::Url(u) => parts.push(u.url),
                    tl::enums::InlineButtonType::WebView(w) => parts.push(w.url),
                    tl::enums::InlineButtonType::Callback(cb) => {
                        parts.push(format!("cb:{:?}", cb.data))
                    }
                    _ => {}
                }
            }
        }
    }
    parts.join("|")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_url_filters_non_resource_and_bot_start_links() {
        assert_eq!(
            resource_url("https://t.me/test_channel", "searchbot").as_deref(),
            Some("https://t.me/test_channel")
        );
        assert_eq!(
            resource_url("https://t.me/test_channel?start=abc", "searchbot"),
            None
        );
        assert_eq!(resource_url("https://t.me/searchbot", "searchbot"), None);
        assert_eq!(
            resource_url("https://t.me/share/url?url=abc", "searchbot"),
            None
        );
        assert_eq!(
            resource_url("https://example.com/test_channel", "searchbot"),
            None
        );
    }

    #[test]
    fn next_page_label_recognizes_common_pagination_buttons() {
        assert!(is_next_page_label("下一页"));
        assert!(is_next_page_label("➡️ 下一页"));
        assert!(is_next_page_label("Next"));
        assert!(is_next_page_label("»"));
        assert!(!is_next_page_label("上一页"));
        assert!(!is_next_page_label("Prev"));
        assert!(!is_next_page_label("频道"));
    }

    #[test]
    fn peer_from_hit_uses_deterministic_id_and_g_tier() {
        let now = Utc::now();
        let peer = peer_from_hit(
            &KeywordHit {
                url: "https://t.me/test_clue_channel".into(),
                title: "线索频道".into(),
                about: String::new(),
                kind: "channel".into(),
            },
            now,
        )
        .expect("peer");
        assert_eq!(peer.id, deterministic_peer_id("test_clue_channel"));
        assert_eq!(peer.tier, "G");
        assert_eq!(peer.status, "active");
        assert_eq!(peer.username.as_deref(), Some("test_clue_channel"));
        assert_eq!(peer.title, "线索频道");
    }

    #[tokio::test]
    async fn wait_for_keyword_task_observes_done_failed_and_missing() {
        use sousou_storage::MemoryStorage;
        let storage: Arc<dyn StorageRepository> = Arc::new(MemoryStorage::new());
        let task = storage
            .create_collection_task(&CollectionTask {
                kind: KIND_KEYWORD_COLLECT.into(),
                target: "test-keyword".into(),
                state: "queued".into(),
                ..Default::default()
            })
            .await
            .expect("create task");
        let writer = storage.clone();
        let id = task.id;
        tokio::spawn(async move {
            sleep(Duration::from_millis(120)).await;
            let _ = writer.finish_collection_task(id, "done", 1, "", None).await;
        });
        assert_eq!(
            wait_for_keyword_task(storage.as_ref(), id, Duration::from_secs(2)).await,
            "done"
        );
        assert_eq!(
            wait_for_keyword_task(storage.as_ref(), 999_999, Duration::from_millis(30)).await,
            "missing"
        );
        let failed = storage
            .create_collection_task(&CollectionTask {
                kind: KIND_KEYWORD_COLLECT.into(),
                target: "fail-keyword".into(),
                state: "queued".into(),
                ..Default::default()
            })
            .await
            .expect("create failed task");
        let _ = storage
            .finish_collection_task(failed.id, "failed", 0, "boom", None)
            .await;
        assert_eq!(
            wait_for_keyword_task(storage.as_ref(), failed.id, Duration::from_secs(1)).await,
            "failed"
        );
    }

    #[test]
    fn append_hits_deduplicates_canonical_targets() {
        let mut dst = Vec::new();
        let mut seen = HashSet::new();
        append_hits(
            &mut dst,
            &mut seen,
            vec![
                KeywordHit {
                    url: "https://t.me/Dedup_Channel".into(),
                    title: "a".into(),
                    about: String::new(),
                    kind: "channel".into(),
                },
                KeywordHit {
                    url: "@dedup_channel".into(),
                    title: "b".into(),
                    about: String::new(),
                    kind: "channel".into(),
                },
            ],
        );
        assert_eq!(dst.len(), 1);
        assert_eq!(dst[0].title, "a");
    }
}
