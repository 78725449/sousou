//! 后台 worker 与周期循环：节点心跳、采集 worker、刷新、发现、协议号清扫。

use super::*;

impl ThreeChannelCrawler {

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


    /// C-5：按节点角色启动采集侧 worker。
    ///
    /// `caps` 是本节点实际承担的角色名（`NodeStartPlan::collector_capabilities()`，空 = 全角色）。
    /// 只启该角色对应的循环：`curator` 起复检循环、`indexer` 起索引维护（由 server 侧挂 janitor），
    /// `crawler` 起 crawl/refresh/discovery/guardian 与节点心跳。
    pub fn spawn_workers_for(
        self: &Arc<Self>,
        concurrency: usize,
        shutdown: watch::Receiver<bool>,
        caps: &[String],
    ) {
        let all = caps.is_empty();
        let has = |role: &str| all || caps.iter().any(|c| c == role);
        if has("crawler") || has("curator") || has("indexer") {
            self.spawn_node_heartbeat(shutdown.clone(), caps.to_vec());
        }
        let lease_secs = self.lease_secs;
        if has("crawler") {
            for worker_idx in 0..concurrency.max(1) {
                self.spawn_crawl_worker(worker_idx, lease_secs, shutdown.clone());
            }
            self.spawn_refresh_loop(shutdown.clone());
            self.spawn_discovery_loop(shutdown.clone());
            self.spawn_pool_guardian(shutdown.clone());
        }
        if has("curator") {
            self.spawn_curator_loop(shutdown);
        }
    }

    /// C-5：`curator` 角色的周期复检循环（`rereview_all`）。
    ///
    /// 间隔来自 `CURATION_REREVIEW_INTERVAL_SECS`（0 = 关闭；只保留后台手动触发）。
    /// 复检是重活（逐 peer 规则门禁 + 可能调 AI），所以首轮先等一个完整间隔，避免启动即打满。
    fn spawn_curator_loop(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let interval_secs = self.curation_rereview_interval_secs;
        if interval_secs == 0 {
            info!("Curator loop disabled (CURATION_REREVIEW_INTERVAL_SECS=0)");
            return;
        }
        let curator = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = sleep(Duration::from_secs(interval_secs)) => {
                        match curator.rereview_all(false).await {
                            Ok(summary) => {
                                info!(
                                    checked = summary.checked,
                                    accepted = summary.accepted,
                                    rejected = summary.rejected,
                                    held = summary.held_for_review,
                                    "Curator cycle finished"
                                );
                            }
                            Err(e) => warn!("Curator cycle failed: {e}"),
                        }
                    }
                }
            }
        });
    }


    /// 节点注册/心跳：主 worker 也是 CollectorNode；任务统一走租约接口领取。
    ///
    /// C-5：`caps` 由调用方按真实角色传入（`NodeStartPlan::collector_capabilities()`），
    /// 不再写死 4 个角色——只跑 searcher 的节点不该在后台节点列表里谎报采集能力。
    fn spawn_node_heartbeat(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>, caps: Vec<String>) {
        let heartbeat = self.clone();
        tokio::spawn(async move {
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
