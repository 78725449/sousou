//! 公开用户名主体采集流水线：门禁 → 初筛 → 抓取 → 发布 → 扇出。
//!
//! 覆盖 `ThreeChannelCrawler` 的公开频道/群主链，以及私有邀请与 Telegraph 文章两个分支。

use super::*;

impl ThreeChannelCrawler {
    /// 目标分派：按 SnowballTarget 类型交给对应通道，本身不承载阶段逻辑。
    pub(super) async fn process(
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
}
