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

/// Orchestrates the 3-Channel Anti-Ban Crawler:
/// - Public `@username` -> Channel 1 (`t.me/s/` zero-account web mirror) + Channel 2 (`getChannelRecommendations` fission)
/// - Private `+invite` -> Channel 3 (`<450` watermark resident userbot pool + dead group eviction)
/// - `telegra.ph` -> ArticleExtractor
fn env_i32(key: &str, default: i32) -> i32 {
    std::env::var(key).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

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
    pub engine: Arc<dyn IndexPort>,
    pub mtproto_pool: Arc<MtprotoAccountPool>,
    /// D01 来源适配器注册表（雪球 / 相似频道 / 关键词搜索引擎 / 搜索群 / 第三方 Bot）。
    pub sources: Arc<SourceRegistry>,
    /// D01 抓取通道注册表（WebMirror / MTProto 邀请 / 文章抽取 / Bot 增量）。
    pub fetch: Arc<FetchRegistry>,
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

impl ThreeChannelCrawler {
    pub async fn new(config: &AppConfig, engine: Arc<dyn IndexPort>) -> Arc<Self> {
        // A-7：storage 从端口取一次，下面注入给 MTProto 池与健康上下文（原先直接 clone 字段）。
        let storage = engine.storage_arc();
        let mtproto_pool = MtprotoAccountPool::initialize(config, storage.clone()).await;
        let node_id = std::env::var("COLLECTOR_NODE_ID")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "node-0".to_string());
        let adapter_policy = AdapterHealthPolicy::from_env();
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
            language_scope: LanguageScope::from_env_value(
                &std::env::var("CRAWLER_LANGUAGES").unwrap_or_else(|_| "zh".into()),
            ),
            min_members_index: env_i32("CRAWLER_MIN_MEMBERS", 100),
            min_members_expand: env_i32("CRAWLER_EXPAND_MIN_MEMBERS", 500),
            backfill_max_messages: config.crawler_max_history_messages.max(1),
            reviewer: AiReviewer::from_env().map(|r| {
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

    /// 目标分派：按 SnowballTarget 类型交给对应通道，本身不承载阶段逻辑。
    async fn process(
        &self,
        raw_target: &str,
        source: &CrawlSource,
        stage: &str,
        lease: Option<&TaskLease>,
    ) -> Result<CrawlOutcome> {
        let Some(parsed) = SnowballTarget::parse_single(raw_target) else {
            return Err(SousouError::Crawler(format!(
                "invalid Telegram/Telegraph target: {raw_target}"
            )));
        };
        match parsed {
            SnowballTarget::PublicUsername(uname) => {
                self.process_public_username(&uname, source, stage, lease).await
            }
            SnowballTarget::PrivateInviteHash(hash) => self.process_private_invite(&hash).await,
            SnowballTarget::TelegraphUrl(url) => self.process_article(&url).await,
        }
    }

    /// 公开用户名通道（Channel 1 首屏 + Channel 2 相似裂变）：
    /// 门禁 → 初筛 → 入库发布 → 扇出。
    async fn process_public_username(
        &self,
        uname: &str,
        source: &CrawlSource,
        stage: &str,
        lease: Option<&TaskLease>,
    ) -> Result<CrawlOutcome> {
        let peer_id = deterministic_peer_id(uname);
        let existing = self.engine.storage().get_peer(peer_id).await.ok().flatten();
        let had_existing = existing.is_some();
        // Taken-down peers stay down: never re-ingest them through discovery.
        if self.is_blacklisted_or_taken_down(peer_id, uname, existing.as_ref()).await {
            return Ok(CrawlOutcome::Rejected("blacklisted".into()));
        }
        let is_full = stage.eq_ignore_ascii_case("full");
        let (checkpoint_key, checkpoint, stop_at) =
            self.load_public_plan(uname, is_full, existing.as_ref()).await;

        // Channel 1: Stateless t.me/s/ web mirror scrape (0 account cost!). The first
        // page decides; history is fetched only for chats that pass every gate.
        let output = self
            .fetch
            .fetch_subject(FetchInput::public_first_page(uname.to_string()))
            .await?;
        if let Some(outcome) = self
            .reject_unindexable_first_page(peer_id, had_existing, &output)
            .await?
        {
            return Ok(outcome);
        }

        let kind = output.kind;
        let member_count = output.peer.member_count;
        let src_peer_id = output.peer.id;
        // Size gate before any (paid) review: automatic discovery skips tiny peers.
        if let Some(outcome) = self
            .reject_too_small(peer_id, had_existing, source, member_count)
            .await?
        {
            return Ok(outcome);
        }

        let curated = match self
            .curate_public_subject(peer_id, uname, had_existing, kind, is_full, &output)
            .await?
        {
            CuratedPublic::Rejected(outcome) => return Ok(outcome),
            CuratedPublic::Proceed(curated) => curated,
        };
        let CuratedPublicSubject {
            verdict,
            review_source,
            ai_adult,
            ai_json,
            rules_verdict,
            sample_posts,
            approved_tier,
            held,
            effective_verdict,
        } = curated;
        let stage_label = if is_full { "full" } else { "shallow" };

        // 浅收录（G）只抓首屏；人工确认后的全量收录（F）才抓历史。
        let mut output = self
            .fetch_public_history(uname, output, is_full, held, stop_at)
            .await?;
        // F 完成策略：频道需有界历史完整翻完；群组只需主体档案+活跃指标。
        // 未完成不写 F、不通知，任务记为 failed，由刷新循环按 full 重试。
        ensure_full_collection_satisfied(uname, kind, is_full, held, &output)?;

        let (admission, count) = self
            .finish_public_collection(
                PublicCollectionInput {
                    uname,
                    peer_id,
                    kind,
                    is_full,
                    held,
                    approved_tier,
                    verdict: &verdict,
                    review_source,
                    ai_adult,
                    effective_verdict: &effective_verdict,
                    ai_json: &ai_json,
                    stage_label,
                    sample_posts: &sample_posts,
                    rules_verdict: &rules_verdict,
                    checkpoint_key: &checkpoint_key,
                    checkpoint: &checkpoint,
                    lease,
                },
                &mut output,
            )
            .await?;
        self.after_public_collection(
            PostPublishInput {
                uname,
                src_peer_id,
                kind,
                member_count,
                is_full,
                held,
                review_source,
                admission: &admission,
                count,
            },
            &mut output,
        )
        .await
    }

    /// 读取检查点与历史抓取停止点（full 阶段从头补；否则续新水位）。
    async fn load_public_plan(
        &self,
        uname: &str,
        is_full: bool,
        existing: Option<&TgPeer>,
    ) -> (String, Option<CrawlCheckpoint>, i64) {
        let checkpoint_key = crawl_checkpoint_key(uname);
        let checkpoint = self
            .engine
            .storage()
            .get_crawl_checkpoint(&checkpoint_key)
            .await
            .ok()
            .flatten();
        let stop_at = public_stop_at(is_full, checkpoint.as_ref(), existing);
        (checkpoint_key, checkpoint, stop_at)
    }

    /// 回填 → 建检查点 → 落库审核结论 → 发布；返回 `(admission, count)`。
    async fn finish_public_collection(
        &self,
        input: PublicCollectionInput<'_>,
        output: &mut WebMirrorCrawlOutput,
    ) -> Result<(AdmissionReview, usize)> {
        let PublicCollectionInput {
            uname,
            peer_id,
            kind,
            is_full,
            held,
            approved_tier,
            verdict,
            review_source,
            ai_adult,
            effective_verdict,
            ai_json,
            stage_label,
            sample_posts,
            rules_verdict,
            checkpoint_key,
            checkpoint,
            lease,
        } = input;
        let pending_gaps = self
            .backfill_gaps_if_needed(uname, output, kind, checkpoint, is_full, held)
            .await?;
        let checkpoint_to_commit = self.build_checkpoint(
            checkpoint_key,
            output,
            is_full,
            checkpoint.as_ref(),
            pending_gaps,
        );
        let admission = self
            .store_subject_verdict(StoreSubjectInput {
                peer_id,
                uname,
                peer: &output.peer,
                kind,
                verdict,
                review_source,
                ai_adult,
                approved_tier,
                effective_verdict,
                ai_json,
                stage_label,
                sample_posts,
                rules_verdict,
            })
            .await?;
        // 浅收录 G 建卡片 + 首屏；F 全量补齐历史；刷新命中缺口时会额外并入本轮回填文档。
        let count = self
            .publish_subject(
                checkpoint_key,
                output,
                approved_tier,
                held,
                &checkpoint_to_commit,
                lease,
            )
            .await?;
        Ok((admission, count))
    }

    /// 发布后处理：F 后置通知 + collector 激活 → 条件扇出（通知 / 相似频道裂变）。
    async fn after_public_collection(
        &self,
        input: PostPublishInput<'_>,
        output: &mut WebMirrorCrawlOutput,
    ) -> Result<CrawlOutcome> {
        let PostPublishInput {
            uname,
            src_peer_id,
            kind,
            member_count,
            is_full,
            held,
            review_source,
            admission,
            count,
        } = input;
        let peer_title = output.peer.title.clone();
        // F 后置通知：只有全量/群档案完成事件发生后才通知提交人（人工通过不提前通知 F）。
        // F 完成同时激活 Bot 管理员的增量监听（仅当 Bot 当前是管理员）。
        if is_full && !held {
            self.notify_admission_approved(admission, &peer_title).await;
            if sousou_core::collector::activate_subject_collection(self.engine.storage(), uname)
                .await
            {
                tracing::info!("collector activated for @{uname} after full collection");
            }
        }
        if held || !is_full {
            return Ok(CrawlOutcome::Indexed(count));
        }
        if review_source != "admin" && member_count < self.min_members_expand {
            return Ok(CrawlOutcome::Indexed(count));
        }
        self.fan_out_public_subject(
            uname,
            src_peer_id,
            kind,
            member_count,
            std::mem::take(&mut output.forward_usernames),
            std::mem::take(&mut output.snowball_targets),
        )
        .await;
        Ok(CrawlOutcome::Indexed(count))
    }

    /// 落库主体状态 + 审核判定 + 审核记录（拒绝分支之外的统一落库口）。
    async fn store_subject_verdict(&self, input: StoreSubjectInput<'_>) -> Result<AdmissionReview> {
        let StoreSubjectInput {
            peer_id,
            uname,
            peer,
            kind,
            verdict,
            review_source,
            ai_adult,
            approved_tier,
            effective_verdict,
            ai_json,
            stage_label,
            sample_posts,
            rules_verdict,
        } = input;
        let stored_peer = indexed_peer_state(peer, ai_adult, approved_tier);
        self.engine.ingest_peer(stored_peer).await?;
        if let Some(tier) = approved_tier {
            let _ = self
                .engine
                .storage()
                .set_peer_tier(peer_id, tier, Some(chrono::Utc::now()))
                .await;
        }
        self.apply_verdict(peer_id, true, effective_verdict, review_source)
            .await?;
        let admission = self
            .record_admission_result(AdmissionResultInput {
                peer_id,
                username: uname,
                peer,
                kind,
                verdict,
                source: review_source,
                ai_json,
                stage: stage_label,
                sample_posts,
                rule_gate: rules_verdict,
            })
            .await;
        Ok(admission)
    }

    /// 黑名单 / 已下线主体早退：true 表示已拒绝（调用方 `return Ok`）。
    async fn is_blacklisted_or_taken_down(
        &self,
        peer_id: i64,
        uname: &str,
        existing: Option<&TgPeer>,
    ) -> bool {
        existing.is_some_and(|p| p.status == PEER_STATUS_HIDDEN)
            || self
                .engine
                .storage()
                .is_peer_blacklisted(peer_id, Some(uname))
                .await
                .unwrap_or(false)
    }

    /// 非人工来源（自动发现）且成员数低于门槛 → TooSmall 拒绝；返回 Some 表示已拒绝。
    async fn reject_too_small(
        &self,
        peer_id: i64,
        had_existing: bool,
        source: &CrawlSource,
        member_count: i32,
    ) -> Result<Option<CrawlOutcome>> {
        if source.is_explicit() || member_count >= self.min_members_index {
            return Ok(None);
        }
        let verdict = Verdict::Reject(
            curation::RejectReason::TooSmall,
            format!("{member_count} members (< {})", self.min_members_index),
        );
        self.apply_verdict(peer_id, had_existing, &verdict, "rules")
            .await?;
        Ok(Some(CrawlOutcome::Rejected("too_small".into())))
    }

    /// 初筛 + 评级推导：拒绝时落审核记录并返回 `None`；
    /// 其余返回 `CuratedPublicSubject`（含 approved_tier / held / effective_verdict）。
    async fn curate_public_subject(
        &self,
        peer_id: i64,
        uname: &str,
        had_existing: bool,
        kind: AccountKind,
        is_full: bool,
        output: &WebMirrorCrawlOutput,
    ) -> Result<CuratedPublic> {
        let (sample, sample_posts) = build_sample(uname, output);
        let CurationOutcome {
            verdict,
            source: review_source,
            ai_adult,
            ai_json,
            rule_gate: rules_verdict,
        } = self.curate(peer_id, &sample, false).await;
        if let Verdict::Reject(reason, _) = &verdict {
            self.apply_verdict(peer_id, had_existing, &verdict, review_source)
                .await?;
            self.record_admission_result(AdmissionResultInput {
                peer_id,
                username: uname,
                peer: &output.peer,
                kind,
                verdict: &verdict,
                source: review_source,
                ai_json: &ai_json,
                stage: if is_full { "full" } else { "shallow" },
                sample_posts: &sample_posts,
                rule_gate: &rules_verdict,
            })
            .await;
            return Ok(CuratedPublic::Rejected(CrawlOutcome::Rejected(
                reason.code().into(),
            )));
        }
        // 只有 AI 初筛通过（G）或人工确认通过（F）才进入索引；规则通过但未接入 AI 时
        // 保持待审核，不自动评级；AI/规则要求人工判断时保持待评级。
        let approved_tier = approve_tier(&verdict, review_source, is_full);
        let held = approved_tier.is_none();
        let effective_verdict = if held && matches!(verdict, Verdict::Accept) {
            Verdict::Review("规则通过，等待人工审核".to_string())
        } else {
            verdict.clone()
        };
        Ok(CuratedPublic::Proceed(CuratedPublicSubject {
            verdict,
            review_source,
            ai_adult,
            ai_json,
            rules_verdict,
            sample_posts,
            approved_tier,
            held,
            effective_verdict,
        }))
    }

    /// F（全量）阶段：抓历史（浅收录 G 只抓首屏）。返回合并后的输出。
    async fn fetch_public_history(
        &self,
        uname: &str,
        output: WebMirrorCrawlOutput,
        is_full: bool,
        held: bool,
        stop_at: i64,
    ) -> Result<WebMirrorCrawlOutput> {
        if is_full && !held {
            return self
                .fetch
                .fetch_subject(FetchInput::public_history(
                    uname.to_string(),
                    output,
                    stop_at,
                ))
                .await;
        }
        Ok(output)
    }


    /// 首屏门禁：不可索引类型 / 别名句柄 / 同一聊天的另一个用户名。
    /// 命中时返回 `Some(Rejected)`，未命中返回 `None` 继续后续阶段。
    async fn reject_unindexable_first_page(
        &self,
        peer_id: i64,
        had_existing: bool,
        output: &WebMirrorCrawlOutput,
    ) -> Result<Option<CrawlOutcome>> {
        if !output.kind.is_indexable() {
            // Bots and personal accounts are dead ends, not searchable content.
            if had_existing {
                self.engine.retire_peer(peer_id).await?;
            }
            return Ok(Some(CrawlOutcome::Rejected(output.kind.label().into())));
        }
        // A secondary username of a channel we index under its primary handle.
        if let Some(primary) = output.primary_username.clone() {
            if had_existing {
                self.engine.retire_peer(peer_id).await?;
            }
            let _ = self
                .engine
                .storage()
                .enqueue_crawl_task(
                    SnowballTarget::PublicUsername(primary.clone()).to_crawl_task(
                        "alias", 45, None,
                    ),
                )
                .await;
            return Ok(Some(CrawlOutcome::Rejected(format!(
                "alias_of:@{primary}"
            ))));
        }
        // A group (or post-less channel) shows no alias hint, so the same chat under
        // another username is spotted by its card instead.
        if let Twins::KeepOther(keep) = self.resolve_twins(&output.peer).await? {
            self.mark_duplicate(peer_id, had_existing, &keep).await?;
            return Ok(Some(CrawlOutcome::Rejected(format!(
                "alias_of:@{keep}"
            ))));
        }
        Ok(None)
    }

    /// RI-03：刷新发现“旧水位 → 新首屏”之间的消息缺口时，做一次有界区间回填；
    /// 剩余缺口留在 checkpoint.pending_gaps，下次刷新继续。全量阶段清空缺口。
    async fn backfill_gaps_if_needed(
        &self,
        uname: &str,
        output: &mut WebMirrorCrawlOutput,
        kind: AccountKind,
        checkpoint: &Option<CrawlCheckpoint>,
        is_full: bool,
        held: bool,
    ) -> Result<Vec<CrawlGap>> {
        let mut pending_gaps = if is_full {
            Vec::new()
        } else {
            checkpoint
                .as_ref()
                .map(|c| c.pending_gaps.clone())
                .unwrap_or_default()
        };
        if kind == AccountKind::Channel && !held && !is_full {
            let watermark = checkpoint.as_ref().map(|c| c.newest_cursor).unwrap_or(0);
            let observed: Vec<i64> = output
                .documents
                .iter()
                .filter_map(|d| d.message_id)
                .collect();
            if let Some(gap) = detect_message_gap(watermark, &observed) {
                pending_gaps = merge_crawl_gaps(&pending_gaps, [gap]);
            }
            if let Some(gap) = pending_gaps.last().copied() {
                let backfill = self
                    .fetch
                    .fetch_subject(FetchInput::public_backfill(
                        uname.to_string(),
                        output.clone(),
                        gap.high.saturating_add(1),
                        gap.low,
                        self.backfill_max_messages,
                    ))
                    .await?;
                let fetched_ids: Vec<i64> = backfill
                    .documents
                    .iter()
                    .filter_map(|d| d.message_id)
                    .collect();
                let remaining = advance_crawl_gap(gap, &fetched_ids);
                pending_gaps.retain(|g| *g != gap);
                if let Some(remaining) = remaining {
                    pending_gaps = merge_crawl_gaps(&pending_gaps, [remaining]);
                }
                crate::incremental_sync::merge_backfill_output(output, backfill);
            }
        }
        Ok(pending_gaps)
    }

    /// 发布一批文档并提交检查点；待人工审核（`held`）只回写检查点、不进索引。
    async fn publish_subject(
        &self,
        checkpoint_key: &str,
        output: &mut WebMirrorCrawlOutput,
        approved_tier: Option<&'static str>,
        held: bool,
        checkpoint_to_commit: &CrawlCheckpoint,
        lease: Option<&TaskLease>,
    ) -> Result<usize> {
        let mut docs: Vec<IndexedDocument> = std::mem::take(&mut output.documents)
            .into_iter()
            .map(|mut d| {
                if let Some(tier) = approved_tier {
                    d.tier = tier.to_string();
                }
                d
            })
            .collect();
        if held {
            // 待人工审核的主体不入索引，但已经完成本次巡检；检查点回写同样受租约围栏保护。
            match self
                .engine
                .storage()
                .upsert_crawl_checkpoint(checkpoint_to_commit, lease)
                .await
            {
                Ok(true) => {}
                Ok(false) => warn!(
                    "crawl task lease lost; checkpoint rejected for {checkpoint_key}"
                ),
                Err(e) => {
                    warn!("could not update crawl checkpoint for {checkpoint_key}: {e}");
                }
            }
            return Ok(0);
        }
        crate::incremental_sync::apply_pending_overlay(
            self.engine.storage(),
            checkpoint_key,
            &mut docs,
        )
        .await?;
        let outcome = self
            .engine
            .publish_documents_with_checkpoint(
                docs,
                Some(checkpoint_to_commit),
                &self.node_id,
                lease,
            )
            .await?;
        // 回填/发布期间积压的删除或编辑在本批次发布后按序回放；
        // 删除墓碑优先于本批次写入，回填后的旧数据不会再复活已删内容。
        crate::incremental_sync::replay_subject_changes(
            self.engine.as_ref(),
            checkpoint_key,
            &self.node_id,
            lease,
        )
        .await?;
        Ok(1 + outcome.stored)
    }

    /// F 完成后的扇出：转发图边、雪球候选、相似频道裂变。
    async fn fan_out_public_subject(
        &self,
        uname: &str,
        src_peer_id: i64,
        kind: AccountKind,
        member_count: i32,
        forward_usernames: Vec<String>,
        snowball_targets: Vec<SnowballTarget>,
    ) {
        self.record_forward_edges(src_peer_id, forward_usernames).await;
        self.record_snowball_candidates(uname, &snowball_targets).await;
        self.enqueue_snowball_targets(src_peer_id, snowball_targets).await;
        self.fission_similar_channels(uname, src_peer_id, kind, member_count).await;
    }

    /// 转发图边：记录 src → 转发来源 的 Forward 边。
    async fn record_forward_edges(&self, src_peer_id: i64, forward_usernames: Vec<String>) {
        // Record forward graph edges for TGCred PageRank!
        for fwd_uname in forward_usernames {
            let dst_id = deterministic_peer_id(&fwd_uname);
            let _ = self
                .engine
                .storage()
                .record_graph_edge(&GraphEdge {
                    src_peer_id,
                    dst_peer_id: dst_id,
                    edge_kind: EdgeKind::Forward,
                    weight: 1.0,
                })
                .await;
        }
    }

    /// D01：雪球候选统一进候选池（source=snowball_message，provider=上游 @username）。
    /// 这些候选由调度器立即转采集队列，因此直接标 queued，不等待人工 harvest。
    async fn record_snowball_candidates(&self, uname: &str, snowball_targets: &[SnowballTarget]) {
        let snowball_links = SnowballSource::links_from_targets(
            "",
            &format!("@{uname}"),
            snowball_targets,
            "queued",
        );
        if !snowball_links.is_empty() {
            let _ =
                crate::discovery_queue::record_links(self.engine.storage(), &snowball_links).await;
        }
    }

    /// Snowball: queue every channel / group / article this one links to.
    /// Private invites need a resident MTProto account; without one they would
    /// only pile up as failures, and refresh crawls rediscover them later anyway.
    async fn enqueue_snowball_targets(
        &self,
        src_peer_id: i64,
        snowball_targets: Vec<SnowballTarget>,
    ) {
        let can_join_private = self.join_private_invites && self.mtproto_pool.active_count() > 0;
        for sb in snowball_targets {
            if matches!(sb, SnowballTarget::PrivateInviteHash(_)) && !can_join_private {
                continue;
            }
            if let SnowballTarget::PublicUsername(dst) = &sb {
                let _ = self
                    .engine
                    .storage()
                    .record_graph_edge(&GraphEdge {
                        src_peer_id,
                        dst_peer_id: deterministic_peer_id(dst),
                        edge_kind: EdgeKind::Link,
                        weight: 0.5,
                    })
                    .await;
            }
            let _ = self
                .engine
                .storage()
                .enqueue_crawl_task(sb.to_crawl_task_typed(CrawlSource::Snowball, 40, None))
                .await;
        }
    }

    /// Channel 2: Official Telegram Similar Channels fission if MTProto pool is loaded.
    /// Spent only on established channels: every lookup costs the account a
    /// resolveUsername plus a recommendations call against its flood budget.
    async fn fission_similar_channels(
        &self,
        uname: &str,
        src_peer_id: i64,
        kind: AccountKind,
        member_count: i32,
    ) {
        if kind == AccountKind::Channel
            && member_count >= SIMILAR_MIN_MEMBERS
            && self.enable_similar_fission
            && self.mtproto_pool.active_count() > 0
        {
            let request = DiscoveryRequest {
                query: uname.to_string(),
                keyword: None,
                provider: Some(format!("@{uname}")),
                target: None,
                options: serde_json::Value::Null,
                entity_urls: Vec::new(),
            };
            match self
                .sources
                .discover_one(&CrawlSource::SimilarChannels, &request)
                .await
            {
                Ok(links) => {
                    for mut link in links {
                        // 立即转采集队列：候选池标 queued，避免后续 harvest 再转一次。
                        link.harvest_state = "queued".to_string();
                        let _ = self.engine.storage().record_discovery_link(&link).await;
                        let sim_id = deterministic_peer_id(&link.username);
                        let _ = self
                            .engine
                            .storage()
                            .record_graph_edge(&GraphEdge {
                                src_peer_id,
                                dst_peer_id: sim_id,
                                edge_kind: EdgeKind::Recommendation,
                                weight: 0.8,
                            })
                            .await;
                        let target = SnowballTarget::PublicUsername(link.username);
                        let _ = self
                            .engine
                            .storage()
                            .enqueue_crawl_task(target.to_crawl_task_typed(
                                CrawlSource::SimilarChannels,
                                55,
                                None,
                            ))
                            .await;
                    }
                }
                Err(e) => warn!("similar channel adapter failed for @{uname}: {e}"),
            }
        }
    }


    async fn process_private_invite(&self, hash: &str) -> Result<CrawlOutcome> {
        if !self.join_private_invites {
            return Ok(CrawlOutcome::Rejected("private_invites_disabled".into()));
        }
        if self.mtproto_pool.active_count() == 0 {
            return Ok(CrawlOutcome::Rejected("needs_mtproto_account".into()));
        }
        // Channel 3: Gated <450 resident private group pool
        let peer = self
            .fetch
            .fetch_peer(FetchInput::private_invite(hash.to_string()))
            .await?;
        self.engine.ingest_peer(peer).await?;
        Ok(CrawlOutcome::Indexed(1))
    }

    async fn process_article(&self, url: &str) -> Result<CrawlOutcome> {
        let doc = self
            .fetch
            .fetch_document(FetchInput::article(url.to_string(), 0, "Telegraph 专栏"))
            .await?;
        self.engine.ingest_document(doc).await?;
        Ok(CrawlOutcome::Indexed(1))
    }

    fn build_checkpoint(
        &self,
        key: &str,
        output: &WebMirrorCrawlOutput,
        is_full: bool,
        existing: Option<&CrawlCheckpoint>,
        pending_gaps: Vec<CrawlGap>,
    ) -> CrawlCheckpoint {
        let prev_newest = existing.map(|c| c.newest_cursor).unwrap_or(0);
        let prev_oldest = existing.map(|c| c.oldest_cursor).unwrap_or(0);
        let newest_cursor = (output.peer.last_crawled_msg_id as i64).max(prev_newest);
        let doc_oldest = output
            .documents
            .iter()
            .filter_map(|d| d.message_id)
            .min()
            .unwrap_or(0);
        let oldest_cursor = if is_full && doc_oldest > 0 {
            if prev_oldest > 0 {
                prev_oldest.min(doc_oldest)
            } else {
                doc_oldest
            }
        } else {
            prev_oldest
        };
        CrawlCheckpoint {
            subject_key: key.to_string(),
            newest_cursor,
            oldest_cursor,
            pending_gaps: merge_crawl_gaps(&pending_gaps, std::iter::empty()),
            updated_at: Some(chrono::Utc::now()),
        }
    }

    /// F 完成后通知提交人（事件身份 `admission:{id}:approved` 幂等）。
    async fn notify_admission_approved(&self, review: &AdmissionReview, title: &str) {
        if review.submitted_by <= 0 {
            return;
        }
        let Some(bot_username) = sousou_core::notify::system_notify_bot(
            self.engine.storage(),
            self.notify_bot_username.as_deref(),
        )
        .await
        else {
            return;
        };
        let display = if title.trim().is_empty() {
            review
                .chat_username
                .clone()
                .unwrap_or_else(|| format!("#{}", review.chat_id))
        } else {
            title.to_string()
        };
        let vars = serde_json::json!({ "频道名": display, "评级": "F" });
        let event = sousou_core::notify::NotifyEvent::new(
            "admission_approved",
            vars,
            format!("admission:{}:approved", review.id),
        );
        if let Err(e) = sousou_core::notify::enqueue_notify_event(
            self.engine.storage(),
            &bot_username,
            review.submitted_by,
            &event,
        )
        .await
        {
            warn!("could not enqueue admission approved notify for {}: {e}", review.id);
        }
    }

    async fn record_admission_result(&self, input: AdmissionResultInput<'_>) -> AdmissionReview {
        let AdmissionResultInput { peer_id, username, peer, kind, verdict, source, ai_json, stage, sample_posts, rule_gate } = input;
        let existing = self.engine.storage().get_admission_review_by_chat(peer_id).await.ok().flatten();
        let is_full = stage.eq_ignore_ascii_case("full");
        let (flow_status, tier) = admission_flow_status(existing.as_ref(), is_full, source, verdict);
        let now = chrono::Utc::now();
        let snapshot = admission_snapshot(
            AdmissionSnapshotInput {
                existing: existing.as_ref(),
                peer,
                username,
                kind,
                is_full,
                sample_posts,
                rule_gate,
                flow_status,
            },
            now,
        );
        let row = AdmissionReview {
            id: existing.as_ref().map(|r| r.id).unwrap_or(0),
            chat_id: peer_id,
            chat_username: Some(username.to_string()),
            chat_title: peer.title.clone(),
            kind: if kind == AccountKind::Group { "group" } else { "channel" }.to_string(),
            origin: existing.as_ref().map(|r| r.origin.clone()).unwrap_or_else(|| "auto_discover".to_string()),
            submitted_by: existing.as_ref().map(|r| r.submitted_by).unwrap_or(0),
            member_count: peer.member_count,
            bot_admin: existing.as_ref().map(|r| r.bot_admin).unwrap_or(false),
            flow_status: flow_status.to_string(),
            tier: tier.clone(),
            tier_since: if matches!(flow_status, "approved") {
                existing
                    .as_ref()
                    .filter(|r| r.tier.eq_ignore_ascii_case(&tier))
                    .and_then(|r| r.tier_since)
                    .or(Some(now))
            } else {
                None
            },
            review_note: existing.as_ref().map(|r| r.review_note.clone()).unwrap_or_default(),
            reviewed_by: existing.as_ref().and_then(|r| r.reviewed_by),
            reviewed_at: existing.as_ref().and_then(|r| r.reviewed_at),
            created_at: existing.as_ref().and_then(|r| r.created_at),
            updated_at: Some(now),
            source_bot_username: existing.as_ref().map(|r| r.source_bot_username.clone()).unwrap_or_default(),
            ai_result: if !ai_json.is_null() && ai_json.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
                ai_json.clone()
            } else {
                existing.as_ref().map(|r| r.ai_result.clone()).unwrap_or_default()
            },
            human_result: existing.as_ref().map(|r| r.human_result.clone()).unwrap_or_default(),
            snapshot,
        };
        let saved = self.engine.storage().upsert_admission_review(&row).await.unwrap_or(row);
        // 审核结论（AI / 人工 / 规则）进入统一标注层；徽章 / 策略统一读 active 标注。
        let anns = sousou_algo::annotate_peer(Some(peer), None, Some(&saved));
        if !anns.is_empty()
            && let Err(e) = self.engine.storage().upsert_annotations(&anns).await
        {
            tracing::warn!("persist peer annotations failed for {}: {e}", saved.chat_id);
        }
        saved
    }

    /// Runs the curation gates for a peer. An earlier admin decision stands (the CSAM
    /// sentinel still applies); otherwise rules run first and the AI reviewer, when
    /// configured, sees whatever the rules accept unless it already accepted this peer.
    /// Returns the final verdict, who produced it ("rules", "ai" or "admin"), the model's
    /// adult-content label (false whenever the model was not asked), its raw payload, and
    /// the deterministic rule-layer verdict (kept for the review drawer's 规则门禁 card).
    /// `fresh_ai` asks the model again even when it accepted this peer before (used after
    /// the review policy changes).
    async fn curate(&self, peer_id: i64, sample: &PeerSample, fresh_ai: bool) -> CurationOutcome {
        let gate = curation::rule_gate(sample, self.language_scope);
        let rules = gate.verdict.clone();
        let prior = self.engine.storage().get_peer_review(peer_id).await.ok().flatten();
        if let Some(p) = &prior
            && p.source == "admin"
        {
            let (verdict, source) = match rules.clone() {
                Verdict::Reject(curation::RejectReason::Csam, _) => (rules.clone(), "rules"),
                _ if p.verdict == "accept" => (Verdict::Accept, "admin"),
                _ => (Verdict::Reject(curation::RejectReason::Policy, format!("admin: {}", p.note)), "admin"),
            };
            return CurationOutcome { verdict, source, ai_adult: false, ai_json: serde_json::json!({}), rule_gate: gate };
        }
        if rules != Verdict::Accept {
            return CurationOutcome { verdict: rules.clone(), source: "rules", ai_adult: false, ai_json: serde_json::json!({}), rule_gate: gate };
        }
        let Some(reviewer) = &self.reviewer else {
            return CurationOutcome { verdict: Verdict::Accept, source: "rules", ai_adult: false, ai_json: serde_json::json!({}), rule_gate: gate };
        };
        if !fresh_ai && prior.as_ref().is_some_and(|p| p.source == "ai" && p.verdict == "accept") {
            return CurationOutcome { verdict: Verdict::Accept, source: "ai", ai_adult: false, ai_json: serde_json::json!({}), rule_gate: gate };
        }
        // The rules above already weighed how much of the feed is casino / laundering ads
        // (and those posts are never indexed), so the model judges the channel's own
        // content: a news channel that sells ad slots to casinos is not a casino.
        let mut own = sample.clone();
        own.messages.retain(|m| !curation::is_harmful_ad(m));
        match reviewer.review(&own).await {
            Ok(r) => {
                sousou_core::heartbeat::ok("ai_review", Some(format!("@{}", sample.username)));
                let ai_json = r.to_json(reviewer.model());
                CurationOutcome { verdict: r.verdict, source: "ai", ai_adult: r.adult, ai_json, rule_gate: gate }
            }
            Err(e) => {
                // A reviewer outage must not stall crawling: fall back to the rules, and
                // record it as a rules decision so the AI gets another look next time.
                warn!("AI review unavailable for @{}: {e}", sample.username);
                sousou_core::heartbeat::err("ai_review", format!("@{}: {e}", sample.username));
                CurationOutcome { verdict: Verdict::Accept, source: "rules", ai_adult: false, ai_json: serde_json::json!({"error": e.to_string()}), rule_gate: gate }
            }
        }
    }

    /// Finds `candidate`'s chat already stored under other usernames and picks the entry
    /// to keep: one a human decided on or that was taken down, otherwise the best-ranked
    /// handle. When `candidate` wins, the other entries are retired here.
    async fn resolve_twins(&self, candidate: &TgPeer) -> Result<Twins> {
        let twins: Vec<TgPeer> = self
            .engine
            .storage()
            .find_peers_by_title(&candidate.title)
            .await?
            .into_iter()
            .filter(|t| t.is_indexed() && curation::same_chat(t, candidate))
            .collect();
        if twins.is_empty() {
            return Ok(Twins::None);
        }
        for t in &twins {
            let admin = matches!(self.engine.storage().get_peer_review(t.id).await, Ok(Some(r)) if r.source == "admin");
            if admin || !t.is_indexed() {
                return Ok(Twins::KeepOther(t.username.clone().unwrap_or_default()));
            }
        }
        let best = twins.iter().min_by_key(|t| curation::username_rank(t)).expect("non-empty");
        if curation::username_rank(best) < curation::username_rank(candidate) {
            return Ok(Twins::KeepOther(best.username.clone().unwrap_or_default()));
        }
        let keep = candidate.username.clone().unwrap_or_default();
        let mut ids = Vec::with_capacity(twins.len());
        for t in &twins {
            self.mark_duplicate(t.id, true, &keep).await?;
            ids.push(t.id);
        }
        Ok(Twins::KeepThis(ids))
    }

    async fn mark_duplicate(&self, peer_id: i64, stored: bool, keep: &str) -> Result<()> {
        let verdict = Verdict::Reject(curation::RejectReason::Duplicate, format!("与 @{keep} 是同一个群/频道"));
        self.apply_verdict(peer_id, stored, &verdict, "rules").await
    }

    /// Records a verdict and enforces it on an already-stored peer.
    async fn apply_verdict(&self, peer_id: i64, stored: bool, verdict: &Verdict, src: &str) -> Result<()> {
        let (verdict_str, reason_code, note) = match verdict {
            Verdict::Accept => ("accept", String::new(), String::new()),
            Verdict::Reject(reason, note) => ("reject", reason.code().to_string(), note.clone()),
            Verdict::Review(note) => {
                // Child-safety holds are flagged so reviewers see them first.
                let code = if note.contains("minor-coded") || note.contains("涉未成年") { "csam_suspect" } else { "needs_human" };
                ("review", code.to_string(), note.clone())
            }
        };
        // Admin decisions are never overwritten by automated passes.
        if let Ok(Some(prior)) = self.engine.storage().get_peer_review(peer_id).await
            && prior.source == "admin"
            && !matches!(verdict, Verdict::Reject(curation::RejectReason::Csam, _))
        {
            return Ok(());
        }
        self.engine
            .storage()
            .record_peer_review(&PeerReview {
                peer_id,
                verdict: verdict_str.into(),
                reason_code: reason_code.clone(),
                source: src.into(),
                note: note.clone(),
                reviewed_at: chrono::Utc::now(),
            })
            .await?;
        if !stored {
            return Ok(());
        }
        match verdict {
            Verdict::Reject(reason, _) if reason.is_harmful() => {
                self.engine.takedown_peer(peer_id, &format!("auto:{}", reason.code()), true).await?;
            }
            Verdict::Reject(_, _) => {
                self.engine.retire_peer(peer_id).await?;
            }
            Verdict::Review(_) => {
                self.engine.storage().set_peer_status(peer_id, PEER_STATUS_HIDDEN).await?;
            }
            Verdict::Accept => {
                if let Ok(Some(p)) = self.engine.storage().get_peer(peer_id).await
                    && !p.is_indexed()
                {
                    self.engine.storage().set_peer_status(peer_id, PEER_STATUS_INDEXED).await?;
                }
            }
        }
        Ok(())
    }

    /// Re-runs curation over every searchable or held peer, from stored data (title,
    /// description, top posts). Used after tightening the gates to clean the index.
    pub async fn rereview_all(&self, fresh_ai: bool) -> Result<RereviewSummary> {
        let mut summary = RereviewSummary::default();
        match self.engine.sweep_cross_posted_ads().await {
            Ok(n) => summary.gated_posts += n,
            Err(e) => warn!("cross-posted ad sweep failed: {e}"),
        }
        let mut retired = std::collections::HashSet::new();
        for peer in self.engine.storage().list_all_peers().await? {
            if retired.contains(&peer.id) {
                continue;
            }
            summary.checked += 1;
            self.rereview_peer(&peer, fresh_ai, &mut retired, &mut summary).await;
        }
        info!("Curation pass finished: {summary:?}");
        sousou_core::heartbeat::ok(
            "rereview",
            format!("checked {}, rejected {}, held {}", summary.checked, summary.rejected, summary.held_for_review),
        );
        Ok(summary)
    }

    /// 单个主体的复检：双胞胎去重 → 安全复扫 → 成人标签 → 人工结论保护 → 体积门槛 → 初筛。
    async fn rereview_peer(
        &self,
        peer: &TgPeer,
        fresh_ai: bool,
        retired: &mut std::collections::HashSet<i64>,
        summary: &mut RereviewSummary,
    ) {
        if self.rereview_peer_twins(peer, retired, summary).await {
            return;
        }
        // Safety first, for every live peer (admin-approved ones too): stored posts are
        // re-checked against the current rules.
        if self.rereview_peer_safety_sweep(peer, summary).await {
            return;
        }
        // Adult label from the name/description (the editable 性相关词 list): applies to
        // every live peer, admin-approved ones included, so the iOS-safe bot hides them.
        let is_adult = self.rereview_peer_adult_label(peer, summary).await;
        if let Ok(Some(prior)) = self.engine.storage().get_peer_review(peer.id).await
            && prior.source == "admin"
        {
            summary.skipped_admin_decided += 1;
            return;
        }
        if self.rereview_peer_too_small(peer, summary).await {
            return;
        }
        let docs = self.engine.storage().list_peer_top_documents(peer.id, curation::SAMPLE_MESSAGES).await.unwrap_or_default();
        let sample = PeerSample {
            username: peer.username.clone().unwrap_or_default(),
            title: peer.title.clone(),
            about: peer.about.clone(),
            member_count: peer.member_count,
            is_group: peer.peer_type != "channel",
            messages: docs.into_iter().map(|d| d.body).filter(|b| !b.trim().is_empty()).collect(),
        };
        let CurationOutcome { verdict, source, ai_adult, .. } = self.curate(peer.id, &sample, fresh_ai).await;
        if ai_adult && !is_adult && self.engine.storage().set_peer_nsfw(peer.id, true).await.unwrap_or(false) {
            summary.marked_adult += 1;
        }
        match &verdict {
            Verdict::Accept => summary.accepted += 1,
            Verdict::Reject(..) => summary.rejected += 1,
            Verdict::Review(_) => summary.held_for_review += 1,
        }
        if let Err(e) = self.apply_verdict(peer.id, true, &verdict, source).await {
            warn!("rereview of peer {} failed: {e}", peer.id);
        }
    }

    /// 双胞胎去重：返回 true 表示本 peer 已被合并（调用方 `return`），false 表示继续后续阶段。
    async fn rereview_peer_twins(
        &self,
        peer: &TgPeer,
        retired: &mut std::collections::HashSet<i64>,
        summary: &mut RereviewSummary,
    ) -> bool {
        match self.resolve_twins(peer).await {
            Ok(Twins::KeepOther(keep)) => {
                summary.duplicates_merged += 1;
                retired.insert(peer.id);
                if let Err(e) = self.mark_duplicate(peer.id, true, &keep).await {
                    warn!("rereview of peer {} failed: {e}", peer.id);
                }
                true
            }
            Ok(Twins::KeepThis(ids)) => {
                summary.duplicates_merged += ids.len();
                retired.extend(ids);
                false
            }
            Ok(Twins::None) => false,
            Err(e) => {
                warn!("duplicate check of peer {} failed: {e}", peer.id);
                false
            }
        }
    }

    /// 安全复扫：返回 true 表示被 hold / 下线（调用方 `return`），false 表示继续。
    async fn rereview_peer_safety_sweep(&self, peer: &TgPeer, summary: &mut RereviewSummary) -> bool {
        match self.engine.sweep_peer_documents(peer.id).await {
            Ok(sweep) => {
                summary.gated_posts += sweep.gated;
                if sweep.unsafe_hidden > 0 {
                    summary.unsafe_posts_hidden += sweep.unsafe_hidden;
                    let now = self.engine.storage().get_peer(peer.id).await.ok().flatten().map(|p| p.status);
                    if now.as_deref() == Some(PEER_STATUS_HIDDEN) {
                        summary.held_for_review += 1;
                        return true; // held (or taken down) by the sweep; keep that decision
                    }
                }
                false
            }
            Err(e) => {
                warn!("safety sweep of peer {} failed: {e}", peer.id);
                false
            }
        }
    }

    /// 成人标签：按名称/简介重新推断并落库；返回落库后的 `is_adult`（原 `is_adult` 状态）。
    async fn rereview_peer_adult_label(&self, peer: &TgPeer, summary: &mut RereviewSummary) -> bool {
        let card = format!("{} {}", peer.title, peer.about);
        let mut is_adult = peer.is_nsfw;
        if !is_adult
            && sousou_algo::infer_nsfw_content(&card, &sousou_algo::extract_media_codes(&card))
            && self.engine.storage().set_peer_nsfw(peer.id, true).await.unwrap_or(false)
        {
            is_adult = true;
            summary.marked_adult += 1;
        }
        is_adult
    }

    /// 体积门槛：自动发现且小于索引门槛、又无群组设置的主体直接拒绝。
    /// 返回 true 表示已拒绝（调用方 `return`）。
    async fn rereview_peer_too_small(&self, peer: &TgPeer, summary: &mut RereviewSummary) -> bool {
        if peer.member_count < self.min_members_index
            && self.engine.storage().get_group_settings(peer.id).await.ok().flatten().is_none()
        {
            let verdict = Verdict::Reject(
                curation::RejectReason::TooSmall,
                format!("{} members (< {})", peer.member_count, self.min_members_index),
            );
            summary.rejected += 1;
            if let Err(e) = self.apply_verdict(peer.id, true, &verdict, "rules").await {
                warn!("rereview of peer {} failed: {e}", peer.id);
            }
            return true;
        }
        false
    }


    /// 租约续约：长采集期间按 lease/3 周期续约，任务完成后由调用方 abort。
    fn spawn_lease_renew(self: &Arc<Self>, lease: TaskLease, lease_secs: i64) -> tokio::task::JoinHandle<()> {
        let crawler = self.clone();
        let every = (lease_secs / 3).max(5) as u64;
        tokio::spawn(async move {
            loop {
                sleep(Duration::from_secs(every)).await;
                match crawler
                    .engine
                    .storage()
                    .renew_crawl_task_lease(&lease, lease_secs)
                    .await
                {
                    Ok(true) => {}
                    _ => break,
                }
            }
        })
    }

    pub fn spawn_workers(
        self: &Arc<Self>,
        concurrency: usize,
        shutdown: watch::Receiver<bool>,
    ) {
        self.spawn_node_heartbeat(shutdown.clone());
        let lease_secs = env_i32("CRAWLER_LEASE_SECS", 300).max(15) as i64;
        for worker_idx in 0..concurrency.max(1) {
            self.spawn_crawl_worker(worker_idx, lease_secs, shutdown.clone());
        }
        self.spawn_refresh_loop(shutdown.clone());
        self.spawn_discovery_loop(shutdown.clone());
        self.spawn_pool_guardian(shutdown);
    }

    /// 节点注册/心跳：主 worker 也是 CollectorNode；任务统一走租约接口领取。
    fn spawn_node_heartbeat(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let heartbeat = self.clone();
        tokio::spawn(async move {
            let caps = vec![
                "crawler".to_string(),
                "curator".to_string(),
                "indexer".to_string(),
                "scheduler".to_string(),
            ];
            let _ = heartbeat
                .engine
                .storage()
                .upsert_collector_node(&heartbeat.node_id, &caps)
                .await;
            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = sleep(Duration::from_secs(30)) => {
                        let _ = heartbeat
                            .engine
                            .storage()
                            .upsert_collector_node(&heartbeat.node_id, &caps)
                            .await;
                    }
                }
            }
        });
    }

    /// 任务 worker：每 2 秒领取一个 crawl 任务并执行（租约续约 + 结果回写）。
    fn spawn_crawl_worker(
        self: &Arc<Self>,
        worker_idx: usize,
        lease_secs: i64,
        mut shutdown: watch::Receiver<bool>,
    ) {
        let crawler = self.clone();
        tokio::spawn(async move {
            info!("Started 3-channel crawler worker #{worker_idx} on node {}", crawler.node_id);
            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = sleep(Duration::from_secs(2)) => {
                        let claimed = crawler
                            .engine
                            .storage()
                            .claim_crawl_task_for_node(&crawler.node_id, lease_secs)
                            .await;
                        let (lease, task) = match claimed {
                            Ok(Some(pair)) => pair,
                            _ => continue,
                        };
                        let renew = crawler.spawn_lease_renew(lease.clone(), lease_secs);
                        let result = crawler.crawl_claimed(&lease, &task).await;
                        renew.abort();
                        match result {
                            Ok(n) => {
                                info!("Crawler worker #{worker_idx} indexed {n} items from {}", task.target);
                                sousou_core::heartbeat::ok("crawler", format!("{} ({n})", task.target));
                            }
                            Err(e) => {
                                warn!("Crawler worker #{worker_idx} skipped {}: {}", task.target, e);
                                sousou_core::heartbeat::err("crawler", format!("{}: {e}", task.target));
                            }
                        }
                    }
                }
            }
        });
    }

    /// Refresh loop: channels are re-crawled every `refresh_hours` so new posts get
    /// indexed and the link graph keeps growing; failed crawls get retried the same way.
    fn spawn_refresh_loop(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let refresher = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = sleep(Duration::from_secs(600)) => {
                        match refresher.engine.storage().requeue_stale_crawls(refresher.refresh_hours, 200).await {
                            Ok(n) => {
                                if n > 0 {
                                    info!("Requeued {n} channels for refresh crawling");
                                }
                                sousou_core::heartbeat::ok("refresh", format!("{n} requeued"));
                            }
                            Err(e) => {
                                warn!("refresh requeue failed: {e}");
                                sousou_core::heartbeat::err("refresh", e);
                            }
                        }
                    }
                }
            }
        });
    }

    /// D01 关键词采集循环：每 30 秒检查一次配置与周期；默认配置 enabled=false 时不产生外呼。
    fn spawn_discovery_loop(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let discovery = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = sleep(Duration::from_secs(30)) => {
                        let config = discovery.discovery_sources_config().await;
                        if !config.enabled || config.sources.iter().all(|s| !s.enabled) {
                            continue;
                        }
                        let now_dt = Utc::now();
                        let now = now_dt.timestamp().max(0) as u64;
                        let last = discovery.last_discovery_cycle_at.load(Ordering::Relaxed);
                        if last != 0 && now.saturating_sub(last) < config.interval_secs {
                            continue;
                        }
                        // 跨节点共享预算：同一时刻只有一个节点抢占这一轮关键词采集，
                        // 租约长度 = 配置周期；节点崩溃后到期由其他节点接管。
                        let lease_until = now_dt
                            + chrono::Duration::seconds(config.interval_secs.max(60) as i64);
                        let claimed = discovery
                            .engine
                            .storage()
                            .try_claim_rate_limit_budget(
                                DISCOVERY_CYCLE_BUDGET_KEY,
                                &discovery.node_id,
                                lease_until,
                                now_dt,
                            )
                            .await;
                        if !matches!(claimed, Ok(Some(_))) {
                            continue;
                        }
                        discovery.last_discovery_cycle_at.store(now, Ordering::Relaxed);
                        match discovery.run_discovery_now(None).await {
                            Ok(summary) => {
                                if summary.discovered > 0 || summary.errors > 0 {
                                    info!(
                                        "Discovery cycle: keywords={} adapters={} discovered={} recorded={} queued={} errors={}",
                                        summary.keywords, summary.adapters, summary.discovered, summary.recorded, summary.queued, summary.errors
                                    );
                                }
                            }
                            Err(e) => warn!("Discovery cycle failed: {e}"),
                        }
                    }
                }
            }
        });
    }

    /// Periodic dead private group eviction loop (<500 group cap guardian).
    fn spawn_pool_guardian(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let pool_guardian = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = sleep(Duration::from_secs(3600)) => {
                        if let Ok(evicted) = pool_guardian
                            .mtproto_pool
                            .evict_dead_resident_groups(pool_guardian.dead_group_days)
                            .await
                            && evicted > 0
                        {
                            info!("Evicted {evicted} inactive private groups to free MTProto account slots");
                        }
                    }
                }
            }
        });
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
