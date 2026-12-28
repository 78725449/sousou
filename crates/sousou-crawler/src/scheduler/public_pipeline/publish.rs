//! 公开主体发布的落库/发布阶段：审核判定落库（`store_subject_verdict`）与
//! 文档批量发布 + 检查点提交（`publish_subject`），以及检查点构造与 F 后置通知。
//!
//! 由 `public_pipeline` 子模块承载；本文件是 `impl ThreeChannelCrawler` 的续写块。
//!
//! 注意：本文件的 `super` 是 `public_pipeline`（不是 `scheduler`），
//! 所以 `use super::super::*;` 才拿到 `scheduler` 里的 crate 内可见项。

use super::super::*;

impl ThreeChannelCrawler {
    /// 落库主体状态 + 审核判定 + 审核记录（拒绝分支之外的统一落库口）。
    pub(super) async fn store_subject_verdict(&self, input: StoreSubjectInput<'_>) -> Result<AdmissionReview> {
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



    /// 发布一批文档并提交检查点；待人工审核（`held`）只回写检查点、不进索引。
    pub(super) async fn publish_subject(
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

    pub(super) fn build_checkpoint(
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
    pub(super) async fn notify_admission_approved(&self, review: &AdmissionReview, title: &str) {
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
