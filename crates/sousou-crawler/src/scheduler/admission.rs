//! 审核结论落库：初筛（curate）、双胞胎归并、判定执行（apply_verdict）与审核记录写入。

use super::*;

impl ThreeChannelCrawler {
    pub(super) async fn record_admission_result(&self, input: AdmissionResultInput<'_>) -> AdmissionReview {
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
    pub(super) async fn curate(&self, peer_id: i64, sample: &PeerSample, fresh_ai: bool) -> CurationOutcome {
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
        own.messages.retain(|m| !sousou_core::safety::is_harmful_ad(m));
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
    pub(super) async fn resolve_twins(&self, candidate: &TgPeer) -> Result<Twins> {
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


    pub(super) async fn mark_duplicate(&self, peer_id: i64, stored: bool, keep: &str) -> Result<()> {
        let verdict = Verdict::Reject(curation::RejectReason::Duplicate, format!("与 @{keep} 是同一个群/频道"));
        self.apply_verdict(peer_id, stored, &verdict, "rules").await
    }


    /// Records a verdict and enforces it on an already-stored peer.
    pub(super) async fn apply_verdict(&self, peer_id: i64, stored: bool, verdict: &Verdict, src: &str) -> Result<()> {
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
}
