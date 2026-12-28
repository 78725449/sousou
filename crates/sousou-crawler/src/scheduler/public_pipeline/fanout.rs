//! F（全量）收录完成后的扇出：转发图边、雪球候选、相似频道裂变。
//!
//! 由 `public_pipeline` 子模块承载；本文件是 `impl ThreeChannelCrawler` 的续写块。
//!
//! 注意：本文件的 `super` 是 `public_pipeline`（不是 `scheduler`），
//! 所以 `use super::super::*;` 才拿到 `scheduler` 里的 crate 内可见项。

use super::super::*;

impl ThreeChannelCrawler {
    /// F 完成后的扇出：转发图边、雪球候选、相似频道裂变。
    pub(super) async fn fan_out_public_subject(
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
}
