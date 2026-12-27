//! 服务端主入口：加载配置、装配各子系统并启动。

use sousou_admin::{run_admin_server, AdminState};
use sousou_bot::MultiBotOrchestrator;
use sousou_core::AppConfig;
use sousou_crawler::ThreeChannelCrawler;
use sousou_index::{seed::seed_demo_ecosystem, SearchEngine};
use sousou_storage::connect_or_fallback;
use std::sync::Arc;
use tokio::sync::watch;
use tokio::time::{sleep, Duration};
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // reqwest uses rustls without a built-in provider; install ring once for every client.
    let _ = sousou_bootstrap::ensure_tls_provider();

    let config = AppConfig::from_env();
    let roles = sousou_core::NodeRoleSet::from_env();
    let plan = roles.start_plan();
    info!(
        roles = ?roles.describe(),
        plan = ?plan,
        "Node roles (SOUSOU_NODE_ROLES; unset = all roles)"
    );
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,sousou=debug")),
        )
        .init();

    info!("Booting SouSou (搜搜) Rust Hybrid Telegram Search Engine...");

    // Vertical profile (R-10): defaults to `video` so the protected baseline is unchanged.
    sousou_algo::vertical::init(&config.vertical_profile);
    info!(profile = sousou_algo::vertical::current().name(), "Vertical profile active");

    // 1. Storage Layer (PostgreSQL + Redis, or seamless embedded MemoryStorage fallback)
    let storage = connect_or_fallback(&config).await;

    // 2. Hybrid Search Engine (Tantivy Jieba/CJK/Code Index + Local ONNX / API Embedder + Qdrant + Home-Mixer)
    let engine = SearchEngine::initialize(&config, storage).await?;
    match engine.storage.get_setting(sousou_algo::keywords::SETTINGS_KEY).await {
        Ok(Some(value)) => match serde_json::from_value::<sousou_algo::keywords::KeywordSets>(value) {
            Ok(sets) => {
                sousou_algo::keywords::replace(sets);
                info!("Restored prohibited-keyword lists edited in the admin console");
            }
            Err(e) => tracing::warn!("Ignoring unreadable keyword lists: {e}"),
        },
        Ok(None) => {}
        Err(e) => tracing::warn!("Could not load keyword lists: {e}"),
    }
    match engine.load_persisted_weights().await {
        Ok(true) => info!("Restored ranking weights saved from the admin console"),
        Ok(false) => {}
        Err(e) => tracing::warn!("Could not load persisted ranking weights: {e}"),
    }

    // Seed showcase data on an empty store so the White-box Explain UI works out-of-the-box
    // locally. Off by default when a real DATABASE_URL is configured (see SEED_DEMO_DATA).
    if config.seed_demo_data {
        seed_demo_ecosystem(&engine).await?;
    }

    // 3. Three-Channel Anti-Ban Crawler (t.me/s/ Web Mirror + MTProto Public Enrich + <450 Resident Pool)
    // A-7：crawler 只依赖 IndexPort，这里把 SearchEngine 擦除成 `Arc<dyn IndexPort>`。
    let index: Arc<dyn sousou_core::IndexPort> = engine.clone();
    let crawler = ThreeChannelCrawler::new(&config, index).await;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    // C-5：采集侧三个角色分开起——`crawler` 起采集 worker、`curator` 起复检循环、`indexer` 起索引维护。
    let collector_caps = plan.collector_capabilities();
    if config.crawler_enabled && !collector_caps.is_empty() {
        crawler.spawn_workers_for(config.crawler_concurrency, shutdown_rx.clone(), &collector_caps);
        info!(caps = ?collector_caps, "Crawler-side roles started on this node");
    } else {
        info!(
            crawler_enabled = config.crawler_enabled,
            crawl_workers = plan.crawl_workers,
            curator_loop = plan.curator_loop,
            index_janitor = plan.index_janitor,
            "Crawler paused on this node"
        );
        sousou_core::heartbeat::ok(
            "crawler",
            "已暂停（开关关闭或本节点无采集角色）".to_string(),
        );
    }

    // 4. Periodic TGCred PageRank & Impersonation Scam Detector Cron Job
    if plan.scheduler {
        let eng = engine.clone();
        let mut rx = shutdown_rx.clone();
        let interval_secs = config.tgcred_recompute_interval_secs.max(60);
        tokio::spawn(async move {
            // First pass shortly after boot (crawlers have had a moment to add edges), then
            // on the interval. Waiting a full interval first meant frequent deploys kept every
            // channel at its 0.20 placeholder forever.
            let mut wait = Duration::from_secs(120);
            loop {
                tokio::select! {
                    _ = rx.changed() => break,
                    _ = sleep(wait) => {
                        match eng.recompute_tgcred_graph().await {
                            Ok(n) => info!("TGCred graph authority recomputed across {n} peers"),
                            Err(e) => {
                                tracing::warn!("TGCred recompute failed: {e}");
                                sousou_core::heartbeat::err("tgcred", e);
                            }
                        }
                        wait = Duration::from_secs(interval_secs);
                    }
                }
            }
        });
    }

    // 5.0 每日日报 Consumer：复用 bot_jobs / notify_templates，不新建通知层。
    // 北京时间 09:00 之后，每天为 digest_subscribed=true 的用户入队一次（dedupe_key 幂等）。
    if plan.scheduler {
        let eng = engine.clone();
        let mut rx = shutdown_rx.clone();
        let bot_username = config.bot_endpoints.first().map(|b| b.username.clone());
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(600));
            loop {
                tokio::select! {
                    _ = rx.changed() => break,
                    _ = ticker.tick() => {
                        let now = chrono::Utc::now();
                        if !sousou_core::digest::digest_send_window_open(now) {
                            continue;
                        }
                        let Some(bot) = bot_username.clone() else { continue };
                        let (queued, total) = sousou_core::digest::enqueue_daily_digests_now(
                            eng.storage.as_ref(),
                            &bot,
                            now,
                        )
                        .await;
                        if queued > 0 {
                            info!(queued, total, "Daily digests enqueued");
                        }
                    }
                }
            }
        });
    }

    // 5.0.1 E02 搜索副作用持久化队列 worker：独立消费 `bot_jobs` 的保留队列，失败自动重试。
    if plan.scheduler || plan.http_server {
        let eng = engine.clone();
        let mut rx = shutdown_rx.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            loop {
                tokio::select! {
                    _ = rx.changed() => break,
                    _ = ticker.tick() => {
                        match sousou_core::side_effect::process_due_side_effect_jobs(
                            eng.storage.as_ref(),
                            "side-effect-worker",
                            32,
                        )
                        .await
                        {
                            Ok(o) if o.processed > 0 || o.retried > 0 || o.failed > 0 => {
                                info!(processed = o.processed, retried = o.retried, failed = o.failed, "Search side effects drained");
                            }
                            Ok(_) => {}
                            Err(e) => tracing::warn!("Search side effect worker failed: {e}"),
                        }
                    }
                }
            }
        });
    }

    // 5.0.2 B11 索引 janitor：物理删除宽限期到期回收 + catalog 历史裁剪 + 增量同步 TTL。
    // C-5：归 `indexer` 角色（以前挂在 `scheduler` 下，只跑 indexer 的节点不会做索引维护）。
    if plan.index_janitor {
        let eng = engine.clone();
        let mut rx = shutdown_rx.clone();
        let interval = Duration::from_secs(config.index_janitor_interval_secs.max(10));
        let policy = sousou_core::RetentionPolicy {
            max_catalog_history: config.index_catalog_history_limit.max(1),
        };
        let crawl_sync_ttl_days = config.crawl_sync_changes_ttl_days.max(1);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            loop {
                tokio::select! {
                    _ = rx.changed() => break,
                    _ = ticker.tick() => {
                        // C-2：增量同步变更缓冲的 TTL 清理（只清理已应用的过期行）。
                        match eng.storage.purge_crawl_sync_changes(crawl_sync_ttl_days).await {
                            Ok(n) if n > 0 => info!(
                                purged_crawl_sync_changes = n,
                                ttl_days = crawl_sync_ttl_days,
                                "crawl_sync_changes TTL cleanup completed"
                            ),
                            Ok(_) => {}
                            Err(e) => tracing::warn!("crawl_sync_changes TTL cleanup failed: {e}"),
                        }
                        match eng.run_index_janitor(&policy).await {
                            Ok(report) if report.purged_deletes > 0 || report.pruned_history > 0 => {
                                info!(
                                    purged_deletes = report.purged_deletes,
                                    pruned_history = report.pruned_history,
                                    remaining_pending = report.remaining_pending_deletes,
                                    remaining_history = report.remaining_history,
                                    "Index janitor completed"
                                );
                            }
                            Ok(_) => {}
                            Err(e) => tracing::warn!("Index janitor failed: {e}"),
                        }
                    }
                }
            }
        });
    }
    // 5. Multi-Bot Matrix Frontend (`SafeIos` Main Bot + `FullAccess` Unrestricted Video Sub-Bots)
    let payment = sousou_payments::PaymentService::from_config(&config, engine.storage.clone());
    if let Some(service) = &payment {
        service.spawn_maintenance(shutdown_rx.clone());
    }
    // 5.1 统一收益引擎周期结算：按北京时间自然日聚合搜索收益 + 邀请奖励（幂等）。
    if plan.scheduler {
        let eng = engine.clone();
        let mut rx = shutdown_rx.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(300));
            loop {
                tokio::select! {
                    _ = rx.changed() => break,
                    _ = ticker.tick() => {
                        match sousou_core::ads::expire_ad_orders(eng.storage.as_ref()).await {
                            Ok(n) if n > 0 => info!(expired = n, "Ad orders expired"),
                            Ok(_) => {}
                            Err(e) => tracing::warn!("Ad expiry failed: {e}"),
                        }
                        match sousou_core::earning::settle_earnings_now(eng.storage.as_ref()).await {
                            Ok(s) if s.credited_cents > 0 || s.duplicates > 0 || s.capped > 0 || !s.days.is_empty() => {
                                info!(
                                    days = ?s.days,
                                    invite = s.invite_credited,
                                    search = s.search_credited,
                                    group_uv = s.group_uv_credited,
                                    credited_cents = s.credited_cents,
                                    duplicates = s.duplicates,
                                    capped = s.capped,
                                    "Earnings settled"
                                );
                            }
                            Ok(_) => {}
                            Err(e) => tracing::warn!("Earnings settlement failed: {e}"),
                        }
                        match sousou_core::ads::settle_ad_revenues_now(eng.storage.as_ref()).await {
                            Ok((n, cents)) if n > 0 => info!(orders = n, cents, "Ad revenue shared"),
                            Ok(_) => {}
                            Err(e) => tracing::warn!("Ad revenue settlement failed: {e}"),
                        }
                    }
                }
            }
        });
    }
    let bot_orchestrator = MultiBotOrchestrator::new(config.clone(), engine.clone(), payment.clone());
    if plan.bot_runtime {
        bot_orchestrator.spawn_all(shutdown_rx, &roles);
    }

    // 6. Axum Web Admin API & White-Box Explain Console
    let admin_state = AdminState {
        config,
        engine,
        crawler,
        payment,
    };

    if plan.scheduler {
        let observer = admin_state.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(600));
            loop {
                ticker.tick().await;
                match sousou_admin::console::recompute_rankings(&observer).await {
                    Ok(summary) => tracing::debug!(
                        "Rankings recomputed: {} boards, {} entries upserted, {} pruned",
                        summary.recomputed,
                        summary.entries_upserted,
                        summary.entries_pruned
                    ),
                    Err(e) => tracing::warn!("Rankings recompute failed: {e}"),
                }
            }
        });
    }

    let admin_server = async move {
        if plan.http_server {
            run_admin_server(admin_state).await?;
        } else {
            info!("HTTP/search server disabled on this node (searcher role not enabled)");
            std::future::pending::<()>().await;
        }
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {
        res = admin_server => {
            res?;
        }
        _ = tokio::signal::ctrl_c() => {
            info!("Received Ctrl+C; initiating graceful shutdown...");
            let _ = shutdown_tx.send(true);
        }
    }

    Ok(())
}
