//! 三通道调度器（`ThreeChannelCrawler`）：准入 / 公开流水线 / 复审 / worker。

use crate::ai_review::AiReviewer;
use chrono::Utc;
use crate::article::ArticleExtractor;
use crate::curation::{self, LanguageScope, PeerSample, Verdict};
use crate::discovery::SnowballTarget;
use crate::fetch_adapter::{crawler_registry, FetchInput, FetchRegistry};
use crate::mtproto_pool::MtprotoAccountPool;
use crate::completion::CrawlCompletionPolicy;
use crate::source_adapters::SnowballSource;
use crate::web_mirror::{deterministic_peer_id, AccountKind, WebMirrorCrawlOutput, WebMirrorScraper};
use sousou_core::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::watch;
use tokio::time::{sleep, Duration};
use tracing::{info, warn};

// Orchestrates the 3-Channel Anti-Ban Crawler:
// - Public `@username` -> Channel 1 (`t.me/s/` zero-account web mirror) + Channel 2 (`getChannelRecommendations` fission)
// - Private `+invite` -> Channel 3 (`<450` watermark resident userbot pool + dead group eviction)
// - `telegra.ph` -> ArticleExtractor

/// Channels smaller than this are not worth a similar-channel lookup.
const SIMILAR_MIN_MEMBERS: i32 = 300;

/// 共享 RateLimitBudget 键：多节点同一时刻只有一个节点抢占一轮关键词采集。
const DISCOVERY_CYCLE_BUDGET_KEY: &str = "discovery:keyword_cycle";

fn crawl_checkpoint_key(username: &str) -> String {
    format!("@{}", username.trim().trim_start_matches('@').to_ascii_lowercase())
}

enum CrawlOutcome {
    Indexed(usize),
    /// Permanently not indexable (bot, personal account, blacklisted, ...).
    Rejected(String),
}

/// 一次 curation 的完整结果：最终结论 + 产出方 + AI 标签 + 规则层原始结论。
/// 规则层结论独立保留，用于审核抽屉「初筛依据」里的规则门禁卡。
struct CurationOutcome {
    verdict: Verdict,
    source: &'static str,
    ai_adult: bool,
    ai_json: serde_json::Value,
    rule_gate: curation::RuleGate,
}

pub struct ThreeChannelCrawler {
    /// A-7：索引端口（`sousou-index::SearchEngine` 实现），采集侧不再依赖 `sousou-index`。
    /// 外部不直接摸字段；采集侧一律经门面方法访问。
    engine: Arc<dyn IndexPort>,
    /// 协议号池：外部不直接摸字段，改用 `set_account_roles` 门面方法。
    mtproto_pool: Arc<MtprotoAccountPool>,
    /// D01 来源适配器注册表（雪球 / 相似频道 / 关键词搜索引擎 / 搜索群 / 第三方 Bot）。
    /// 外部不直接摸字段，改用 `validate_discovery_sources_config` 门面方法。
    sources: Arc<SourceRegistry>,
    /// D01 抓取通道注册表（WebMirror / MTProto 邀请 / 文章抽取 / Bot 增量）。
    fetch: Arc<FetchRegistry>,
    /// 上一轮自动关键词采集时间（unix 秒；0 = 尚未运行）。
    last_discovery_cycle_at: AtomicU64,
    /// 多节点采集节点身份（主 worker 也注册为 CollectorNode）。
    node_id: String,
    /// 系统通知发送 Bot（优先 env 主 Bot，否则运行期回退到最早启用的系统 DB BOT）。
    notify_bot_username: Option<String>,
    enable_similar_fission: bool,
    join_private_invites: bool,
    dead_group_days: i64,
    refresh_hours: i64,
    language_scope: LanguageScope,
    reviewer: Option<Arc<AiReviewer>>,
    /// Automatically discovered peers below this many members are not indexed.
    min_members_index: i32,
    /// Links are only followed from peers with at least this many members (admin seeds
    /// excepted), which starves networks of tiny spam groups that link to each other.
    min_members_expand: i32,
    /// RI-03：单次刷新用于缺口回填的最大消息预算（复用历史抓取上限）。
    backfill_max_messages: usize,
    /// 采集任务租约有效期（秒；`CRAWLER_LEASE_SECS`）。
    lease_secs: i64,
    /// C-5：`curator` 角色周期复检间隔（秒；0 = 关闭周期复检）。
    curation_rereview_interval_secs: u64,
}

/// Counts from a curation pass over already-indexed peers.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct RereviewSummary {
    pub checked: usize,
    pub accepted: usize,
    pub rejected: usize,
    pub held_for_review: usize,
    pub skipped_admin_decided: usize,
    /// Extra usernames of one chat folded into its main entry.
    pub duplicates_merged: usize,
    /// Peers newly labelled adult (hidden from the iOS-safe bot).
    pub marked_adult: usize,
    /// Stored posts newly hidden by the safety sweep (their channels are held or taken down).
    pub unsafe_posts_hidden: usize,
    /// Stored posts hidden/reclassified by value rules (lure ads, noise, harmful content).
    pub gated_posts: usize,
}

/// Outcome of looking for the same chat under other public usernames.
enum Twins {
    None,
    /// Another handle is the main entry; this one is an alias of it.
    KeepOther(String),
    /// This handle is the main entry; these peer ids were retired as its aliases.
    KeepThis(Vec<i64>),
}

mod admission;
mod public_pipeline;
mod rereview;
mod workers;

impl ThreeChannelCrawler {
    pub async fn new(config: &AppConfig, engine: Arc<dyn IndexPort>) -> Arc<Self> {
        // A-7：storage 从端口取一次，下面注入给 MTProto 池与健康上下文（原先直接 clone 字段）。
        let storage = engine.storage_arc();
        let mtproto_pool = MtprotoAccountPool::initialize(config, storage.clone()).await;
        let node_id = sousou_core::collector_node_id();
        let adapter_policy = AdapterHealthPolicy {
            failure_threshold: config.adapter_health_failure_threshold,
            cooldown_secs: config.adapter_health_cooldown_secs,
            probe_lease_secs: config.adapter_health_probe_lease_secs,
        };
        let sources = Arc::new(
            crate::discovery_sources::builtin_registry(mtproto_pool.clone())
                .with_health(storage.clone(), node_id.clone(), adapter_policy),
        );
        let web_mirror = Arc::new(WebMirrorScraper::new(config.crawler_max_history_messages));
        let articles = Arc::new(ArticleExtractor::new());
        let fetch = Arc::new(
            crawler_registry(
                web_mirror.clone(),
                mtproto_pool.clone(),
                articles.clone(),
            )
            .with_health(storage.clone(), node_id.clone(), adapter_policy),
        );
        Arc::new(Self {
            engine,
            mtproto_pool,
            sources,
            fetch,
            last_discovery_cycle_at: AtomicU64::new(0),
            node_id,
            notify_bot_username: config.bot_endpoints.first().map(|b| b.username.clone()),
            enable_similar_fission: config.crawler_enable_similar_channels,
            join_private_invites: config.crawler_join_private_invites,
            dead_group_days: config.crawler_dead_group_days,
            refresh_hours: config.crawler_refresh_hours,
            language_scope: LanguageScope::from_env_value(&config.crawler_languages),
            min_members_index: config.crawler_min_members,
            min_members_expand: config.crawler_expand_min_members,
            backfill_max_messages: config.crawler_max_history_messages.max(1),
            lease_secs: config.crawler_lease_secs,
            curation_rereview_interval_secs: config.curation_rereview_interval_secs,
            reviewer: AiReviewer::from_config(config).map(|r| {
                info!("AI curation enabled (model {})", r.model());
                Arc::new(r)
            }),
        })
    }


    /// D01 数据源配置（app_settings.discovery_sources）。
    pub async fn discovery_sources_config(&self) -> crate::discovery_sources::DiscoverySourcesConfig {
        crate::discovery_sources::load_config(self.engine.storage()).await
    }


    /// 保存数据源配置：先校验适配器注册 / 周期 / 目标，再落库。
    pub async fn save_discovery_sources_config(
        &self,
        config: &crate::discovery_sources::DiscoverySourcesConfig,
    ) -> Result<()> {
        crate::discovery_sources::validate_config(&self.sources, config)?;
        crate::discovery_sources::save_config(self.engine.storage(), config).await
    }


    /// 后台修改某个协议号的账号角色（统一门面，外部不直接摸 `mtproto_pool` 字段）。
    pub async fn set_account_roles(
        &self,
        account_id: &str,
        raw_roles: &[String],
    ) -> Option<sousou_core::CrawlerAccount> {
        self.mtproto_pool.set_account_roles(account_id, raw_roles).await
    }

    /// 测试用：替换抓取通道注册表（生产代码只在 `new` 里装配一次）。
    ///
    /// 之所以开这个口子：集成测试要在构造后注入脚本化的 `FetchAdapter`，
    /// 而 `fetch` 字段已收为私有，不让外部直接改。
    #[doc(hidden)]
    pub fn set_fetch_registry(&mut self, registry: FetchRegistry) {
        self.fetch = Arc::new(registry);
    }

    /// 已注册的来源适配器及其是否接受关键词输入（后台「可用来源」列表用）。
    pub fn discovery_source_kinds(&self) -> Vec<(sousou_core::CrawlSource, bool)> {
        self.sources
            .kinds()
            .into_iter()
            .map(|kind| {
                let keyword_driven = self
                    .sources
                    .get(&kind)
                    .map(|a| a.keyword_driven())
                    .unwrap_or(false);
                (kind, keyword_driven)
            })
            .collect()
    }

    /// 校验数据源配置（后台保存前预校验；`save_discovery_sources_config` 内部也会再校验一次）。
    pub fn validate_discovery_sources_config(
        &self,
        config: &crate::discovery_sources::DiscoverySourcesConfig,
    ) -> Result<()> {
        crate::discovery_sources::validate_config(&self.sources, config)
    }

    /// 立即跑一轮关键词采集（可用于后台“立即执行”或单关键词验证）。
    pub async fn run_discovery_now(
        &self,
        override_keyword: Option<&str>,
    ) -> Result<crate::discovery_sources::DiscoveryCycleSummary> {
        let config = self.discovery_sources_config().await;
        if !config.enabled && override_keyword.is_none() {
            return Err(SousouError::Config("数据源未启用".into()));
        }
        let summary = crate::discovery_sources::run_discovery_cycle(
            self.engine.storage(),
            &self.sources,
            &config,
            override_keyword,
        )
        .await?;
        self.last_discovery_cycle_at
            .store(Utc::now().timestamp().max(0) as u64, Ordering::Relaxed);
        Ok(summary)
    }


    /// Crawls one target right away (admin "crawl now") with the same bookkeeping as
    /// the background workers. Returns the number of items indexed.
    pub async fn process_target(&self, raw_target: &str) -> Result<usize> {
        let Some(parsed) = SnowballTarget::parse_single(raw_target) else {
            return Err(SousouError::Crawler(format!(
                "invalid Telegram/Telegraph target: {raw_target}"
            )));
        };
        self.crawl(&parsed.to_crawl_task("admin", 95, None)).await
    }


    /// 直接执行（后台“立即抓取”/后台进程内调用）：按 target 记录结果。
    pub async fn crawl(&self, task: &CrawlTask) -> Result<usize> {
        let result = self.process(&task.target, &task.source, &task.stage, None).await;
        self.record_crawl_outcome(task, None, &result).await;
        Self::into_crawl_result(result)
    }


    /// 通过统一任务租约领取的任务：完成/失败按 TaskLease 围栏回写（多节点可接管）。
    pub async fn crawl_claimed(&self, lease: &TaskLease, task: &CrawlTask) -> Result<usize> {
        let result = self.process(&task.target, &task.source, &task.stage, Some(lease)).await;
        self.record_crawl_outcome(task, Some(lease), &result).await;
        Self::into_crawl_result(result)
    }


    async fn record_crawl_outcome(
        &self,
        task: &CrawlTask,
        lease: Option<&TaskLease>,
        result: &Result<CrawlOutcome>,
    ) {
        let (state, reason) = match result {
            Ok(CrawlOutcome::Indexed(_)) => ("indexed", None),
            Ok(CrawlOutcome::Rejected(why)) => ("rejected", Some(why.clone())),
            Err(e) => ("failed", Some(e.to_string())),
        };
        let write = match lease {
            Some(lease) => self
                .engine
                .storage()
                .complete_crawl_task_leased(lease, state, reason.as_deref())
                .await
                .map(|_| ()),
            None => self
                .engine
                .storage()
                .finish_crawl_task(task, state, reason.as_deref())
                .await,
        };
        if let Err(e) = write {
            warn!("could not record crawl outcome for {}: {e}", task.target);
        }
    }


    fn into_crawl_result(result: Result<CrawlOutcome>) -> Result<usize> {
        match result {
            Ok(CrawlOutcome::Indexed(n)) => Ok(n),
            Ok(CrawlOutcome::Rejected(why)) => Err(SousouError::Crawler(format!("not indexable: {why}"))),
            Err(e) => Err(e),
        }
    }
}

/// 初筛输入：样本帖（规则/AI 共用）+ 存库用的样本摘要（后台审核抽屉「初筛依据」）。
fn build_sample(
    uname: &str,
    output: &WebMirrorCrawlOutput,
) -> (PeerSample, Vec<serde_json::Value>) {
    let sample = PeerSample {
        username: uname.to_string(),
        title: output.peer.title.clone(),
        about: output.peer.about.clone(),
        member_count: output.peer.member_count,
        is_group: output.kind == AccountKind::Group,
        messages: output
            .documents
            .iter()
            .rev()
            .filter(|d| !d.body.trim().is_empty())
            .take(curation::SAMPLE_MESSAGES)
            .map(|d| d.body.clone())
            .collect(),
    };
    // 初筛依据：首屏抓取的 8 条样本帖（规则与 AI 的输入），随审核记录落库供后台审查。
    let sample_posts: Vec<serde_json::Value> = output
        .documents
        .iter()
        .rev()
        .filter(|d| !d.body.trim().is_empty())
        .take(curation::SAMPLE_MESSAGES)
        .map(|d| {
            serde_json::json!({
                "body": d.body.chars().take(200).collect::<String>(),
                "views": d.views,
                "published_at": d.published_at,
                "kind": d.doc_kind.as_str(),
            })
        })
        .collect();
    (sample, sample_posts)
}

/// 只有 AI 初筛通过（G）或人工确认通过（F）才进入索引；规则通过但未接入 AI 时
/// 保持待审核，不自动评级；AI/规则要求人工判断时保持待评级。
fn approve_tier(verdict: &Verdict, review_source: &str, is_full: bool) -> Option<&'static str> {
    match verdict {
        Verdict::Accept if is_full => Some("F"),
        Verdict::Accept if review_source == "ai" => Some("G"),
        Verdict::Accept if review_source == "admin" || review_source == "human_approved" => {
            Some(if is_full { "F" } else { "G" })
        }
        _ => None,
    }
}

/// 主体落库前的状态投影：被 hold 的隐藏、有评级的位置 indexed；`is_nsfw` 叠加 AI 判定。
fn indexed_peer_state(peer: &TgPeer, ai_adult: bool, approved_tier: Option<&str>) -> TgPeer {
    let mut p = peer.clone();
    p.is_nsfw |= ai_adult;
    match approved_tier {
        Some(tier) => {
            p.status = PEER_STATUS_INDEXED.into();
            p.tier = tier.to_string();
            p.tier_since = Some(chrono::Utc::now());
        }
        None => {
            p.status = PEER_STATUS_HIDDEN.into();
            p.tier = String::new();
            p.tier_since = None;
        }
    }
    p
}

/// 审核流程状态与评级推导：已有人工确认的 F/E/D 不因重采集降级；
/// 其余按 (stage, source, verdict) 三态推出 flow_status / tier。
fn admission_flow_status(
    existing: Option<&AdmissionReview>,
    is_full: bool,
    source: &str,
    verdict: &Verdict,
) -> (&'static str, String) {
    let is_admin_decision = source == "admin" || source == "human_approved";
    // 已有人工确认的 F/E/D 不因重采集降级。
    let keep_existing_approved = existing.is_some_and(|r| {
        r.flow_status == "approved" && matches!(r.tier.to_ascii_uppercase().as_str(), "F" | "E" | "D")
    });
    let (flow_status, tier) = if keep_existing_approved {
        ("approved", existing.map(|r| r.tier.clone()).unwrap_or_default())
    } else {
        match (is_full, source, verdict) {
            (_, _, Verdict::Reject(_, _)) => {
                (if is_admin_decision { "human_rejected" } else { "rejected" }, String::new())
            }
            (_, _, Verdict::Review(_)) => ("pending_rating", String::new()),
            (true, _, Verdict::Accept) => ("approved", "F".to_string()),
            // AI 初筛通过只给 G（浅收录）；人工确认才给 F。
            (false, "ai", Verdict::Accept) => ("approved", "G".to_string()),
            // 人工直接抓取（admin 手动）或已有管理员结论：视为浅收录通过 G。
            (false, "admin" | "human_approved", Verdict::Accept) => ("approved", "G".to_string()),
            // 仅规则通过（未配置 AI 或 AI 不可用）：进入待审核，不自动评级。
            (false, _, Verdict::Accept) => ("pending_review", String::new()),
        }
    };
    let tier = if tier.is_empty() {
        existing.map(|r| r.tier.clone()).unwrap_or_default()
    } else {
        tier
    };
    (flow_status, tier)
}

/// `record_admission_result` 的输入：审核结论 + 样本摘要 + 规则门禁卡。
struct AdmissionResultInput<'a> {
    peer_id: i64,
    username: &'a str,
    peer: &'a TgPeer,
    kind: AccountKind,
    verdict: &'a Verdict,
    source: &'a str,
    ai_json: &'a serde_json::Value,
    stage: &'a str,
    sample_posts: &'a [serde_json::Value],
    rule_gate: &'a curation::RuleGate,
}

/// 审核抽屉「初筛依据」快照的输入：主体信息 + 样本帖 + 规则门禁卡。
struct AdmissionSnapshotInput<'a> {
    existing: Option<&'a AdmissionReview>,
    peer: &'a TgPeer,
    username: &'a str,
    kind: AccountKind,
    is_full: bool,
    sample_posts: &'a [serde_json::Value],
    rule_gate: &'a curation::RuleGate,
    flow_status: &'a str,
}

/// 审核抽屉「初筛依据」快照：主体信息 + 样本帖 + 规则门禁卡（verdict / reason_code / note / checks）。
fn admission_snapshot(input: AdmissionSnapshotInput<'_>, now: chrono::DateTime<chrono::Utc>) -> serde_json::Value {
    let AdmissionSnapshotInput {
        existing,
        peer,
        username,
        kind,
        is_full,
        sample_posts,
        rule_gate,
        flow_status,
    } = input;
    // 规则层通过但尚未接入 AI / 未人工确认：在规则门禁卡里说明为什么停在待审核。
    let rule_verdict = &rule_gate.verdict;
    let rule_gate_note = match (rule_verdict, flow_status) {
        (Verdict::Accept, "pending_review") => "规则通过，未接入 AI，等待人工审核".to_string(),
        (Verdict::Accept, "pending_rating") => "规则通过，等待人工复核".to_string(),
        (Verdict::Accept, _) => String::new(),
        (Verdict::Reject(_, n), _) => n.clone(),
        (Verdict::Review(n), _) => n.clone(),
    };
    serde_json::json!({
        "channel": existing.map(|r| r.source_bot_username.clone()).unwrap_or_default(),
        "kind": if kind == AccountKind::Group { "group" } else { "channel" },
        "chat_title": peer.title,
        "chat_username": username,
        "about": peer.about,
        "member_count": peer.member_count,
        "online_count": peer.online_count,
        "avg_views": peer.avg_views,
        "tgcred_score": peer.tgcred_score,
        "quality_score": peer.quality_score,
        "stage": if is_full { "full" } else { "shallow" },
        "sample_posts": sample_posts,
        "rule_gate": {
            "verdict": match rule_verdict {
                Verdict::Accept => "accept",
                Verdict::Reject(_, _) => "reject",
                Verdict::Review(_) => "review",
            },
            // 判定结论的稳定原因码（与 peer_reviews.reason_code 同一套取值）。
            "reason_code": match rule_verdict {
                Verdict::Reject(r, _) => r.code(),
                Verdict::Review(n) if n.contains("minor-coded") || n.contains("涉未成年") => "csam_suspect",
                Verdict::Review(_) => "needs_human",
                Verdict::Accept => "",
            },
            "note": rule_gate_note,
            // 逐项打分依据：每条门禁的实测值 / 阈值 / 是否命中（与结论同一次计算产出）。
            "checks": rule_gate.checks,
        },
        "captured_at": now,
    })
}

/// `curate_public_subject` 的产出：拒绝（带回原 `CrawlOutcome`）或继续后续阶段。
enum CuratedPublic {
    Rejected(CrawlOutcome),
    Proceed(CuratedPublicSubject),
}

/// 初筛通过后的公开主体上下文（阶段之间传递）。
struct CuratedPublicSubject {
    verdict: Verdict,
    review_source: &'static str,
    ai_adult: bool,
    ai_json: serde_json::Value,
    rules_verdict: curation::RuleGate,
    sample_posts: Vec<serde_json::Value>,
    approved_tier: Option<&'static str>,
    held: bool,
    effective_verdict: Verdict,
}

/// 历史抓取的停止点：full 阶段从头补（0）；否则从 checkpoint 的新水位或已抓到的最大 msg id 续。
fn public_stop_at(
    is_full: bool,
    checkpoint: Option<&CrawlCheckpoint>,
    existing: Option<&TgPeer>,
) -> i64 {
    if is_full {
        0
    } else if let Some(cursor) = checkpoint.map(|c| c.newest_cursor).filter(|c| *c > 0) {
        cursor
    } else {
        existing.map(|p| p.last_crawled_msg_id as i64).unwrap_or(0)
    }
}

/// `store_subject_verdict` 的输入：主体/审核结论/评级 + 审核记录所需元数据。
struct StoreSubjectInput<'a> {
    peer_id: i64,
    uname: &'a str,
    peer: &'a TgPeer,
    kind: AccountKind,
    verdict: &'a Verdict,
    review_source: &'a str,
    ai_adult: bool,
    approved_tier: Option<&'static str>,
    effective_verdict: &'a Verdict,
    ai_json: &'a serde_json::Value,
    stage_label: &'a str,
    sample_posts: &'a [serde_json::Value],
    rules_verdict: &'a curation::RuleGate,
}

/// F（全量）完成策略校验：频道需有界历史翻完，群组只需档案 + 活跃指标。
fn ensure_full_collection_satisfied(
    uname: &str,
    kind: AccountKind,
    is_full: bool,
    held: bool,
    output: &WebMirrorCrawlOutput,
) -> Result<()> {
    if is_full && !held {
        let policy = CrawlCompletionPolicy::for_kind(kind);
        if !policy.satisfied(output) {
            return Err(SousouError::Crawler(format!(
                "full collection incomplete for @{uname}: {policy:?}"
            )));
        }
    }
    Ok(())
}

/// `finish_public_collection` 的输入：回填 / 建检查点 / 落库审核结论 + 发布所需的全部上下文。
struct PublicCollectionInput<'a> {
    uname: &'a str,
    peer_id: i64,
    kind: AccountKind,
    is_full: bool,
    held: bool,
    approved_tier: Option<&'static str>,
    verdict: &'a Verdict,
    review_source: &'a str,
    ai_adult: bool,
    effective_verdict: &'a Verdict,
    ai_json: &'a serde_json::Value,
    stage_label: &'a str,
    sample_posts: &'a [serde_json::Value],
    rules_verdict: &'a curation::RuleGate,
    checkpoint_key: &'a str,
    checkpoint: &'a Option<CrawlCheckpoint>,
    lease: Option<&'a TaskLease>,
}

/// `after_public_collection` 的输入：发布后的通知 / 扇出判定上下文。
struct PostPublishInput<'a> {
    uname: &'a str,
    src_peer_id: i64,
    kind: AccountKind,
    member_count: i32,
    is_full: bool,
    held: bool,
    review_source: &'a str,
    admission: &'a AdmissionReview,
    count: usize,
}
