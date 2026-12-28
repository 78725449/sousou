//! 存量复检（rereview_all）：去重、安全复扫、成人标签、体积门禁与重跑初筛。

use super::*;

impl ThreeChannelCrawler {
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
            && sousou_core::safety::infer_nsfw_content(&card, &sousou_algo::extract_media_codes(&card))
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
}
