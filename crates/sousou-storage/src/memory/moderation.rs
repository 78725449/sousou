//! `moderation` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl ModerationStore for MemoryStorage {
    async fn create_report(&self, reporter_uid: Option<i64>, target: &str, reason: &str) -> Result<i64> {
        self.create_moderation_event(
            "report",
            reporter_uid,
            target,
            reason,
            serde_json::json!({}),
        )
        .await
    }

    async fn create_moderation_event(
        &self,
        event_type: &str,
        reporter_uid: Option<i64>,
        target: &str,
        reason: &str,
        snapshot: serde_json::Value,
    ) -> Result<i64> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.reports.write().push(ContentReport {
            id,
            reporter_uid,
            target: target.to_string(),
            reason: reason.to_string(),
            status: "open".into(),
            resolution: None,
            created_at: Utc::now(),
            resolved_at: None,
            event_type: if event_type.trim().is_empty() {
                "report".to_string()
            } else {
                event_type.trim().to_string()
            },
            snapshot,
        });
        Ok(id)
    }

    async fn list_reports(&self, status: Option<&str>, limit: usize) -> Result<Vec<ContentReport>> {
        Ok(self
            .reports
            .read()
            .iter()
            .rev()
            .filter(|r| status.map(|s| r.status == s).unwrap_or(true))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn get_report(&self, id: i64) -> Result<Option<ContentReport>> {
        Ok(self.reports.read().iter().find(|r| r.id == id).cloned())
    }

    async fn resolve_report(&self, id: i64, status: &str, resolution: &str) -> Result<Option<ContentReport>> {
        let mut list = self.reports.write();
        let Some(r) = list.iter_mut().find(|r| r.id == id) else {
            return Ok(None);
        };
        r.status = status.to_string();
        r.resolution = Some(resolution.to_string());
        r.resolved_at = Some(Utc::now());
        Ok(Some(r.clone()))
    }

    async fn remove_blacklist_rule(&self, id: i64) -> Result<bool> {
        let removed = {
            let mut rules = self.blacklist.write();
            let Some(pos) = rules.iter().position(|r| r.0 == id) else {
                return Ok(false);
            };
            rules.remove(pos)
        };
        let (_, rule_type, pattern, _) = removed;
        let uname = pattern.trim_start_matches('@').to_ascii_lowercase();
        for mut p in self.peers.iter_mut() {
            let hit = match rule_type.as_str() {
                "peer_id" => p.id.to_string() == pattern,
                "username" => p.username.as_deref().map(|u| u.to_ascii_lowercase()) == Some(uname.clone()),
                _ => false,
            };
            if hit && p.status == PEER_STATUS_HIDDEN {
                p.status = PEER_STATUS_INDEXED.into();
            }
        }
        Ok(true)
    }

    async fn set_peer_status(&self, peer_id: i64, status: &str) -> Result<bool> {
        let Some(mut p) = self.peers.get_mut(&peer_id) else {
            return Ok(false);
        };
        p.status = status.to_string();
        Ok(true)
    }

    async fn set_document_status(&self, doc_id: &str, status: &str) -> Result<bool> {
        let Some(mut d) = self.docs.get_mut(doc_id) else {
            return Ok(false);
        };
        d.status = status.to_string();
        Ok(true)
    }

    async fn hidden_document_ids(&self, doc_ids: &[String]) -> Result<std::collections::HashSet<String>> {
        let mut out = std::collections::HashSet::new();
        for id in doc_ids {
            if let Some(d) = self.docs.get(id) {
                if d.status == PEER_STATUS_HIDDEN {
                    out.insert(id.clone());
                }
            }
        }
        Ok(out)
    }

    async fn get_user_profiles(&self, tg_user_ids: &[i64]) -> Result<HashMap<i64, TgUserProfile>> {
        let mut out = HashMap::new();
        for id in tg_user_ids {
            if let Some(p) = self.user_profiles.get(id) {
                out.insert(*id, p.clone());
            }
        }
        Ok(out)
    }

    async fn upsert_user_profile(&self, profile: &TgUserProfile) -> Result<()> {
        let mut entry = self.user_profiles.entry(profile.tg_user_id).or_default();
        let uname = profile.username.trim().trim_start_matches('@');
        if !uname.is_empty() {
            entry.username = uname.to_string();
        }
        let nick = profile.nickname.trim();
        if !nick.is_empty() {
            entry.nickname = nick.to_string();
        }
        entry.tg_user_id = profile.tg_user_id;
        Ok(())
    }

    async fn set_peer_tier(
        &self,
        peer_id: i64,
        tier: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<bool> {
        let Some(mut p) = self.peers.get_mut(&peer_id) else {
            return Ok(false);
        };
        p.tier = tier.trim().to_ascii_uppercase();
        p.tier_since = since;
        p.updated_at = Utc::now();
        Ok(true)
    }

    async fn graduate_expired_newcomers(&self, cutoff: DateTime<Utc>) -> Result<usize> {
        // 与 PG 的两条独立 UPDATE 对齐：tg_peers 与 admission_reviews 各自按
        // `tier = 'F' AND tier_since <= cutoff` 升级，互不关联。
        // 返回值只数 tg_peers（PG 侧 `Ok(res.rows_affected())`）。
        let mut n = 0usize;
        for mut e in self.peers.iter_mut() {
            let p = e.value_mut();
            if p.tier.eq_ignore_ascii_case("F") && p.tier_since.is_some_and(|t| t <= cutoff) {
                p.tier = "E".to_string();
                p.tier_since = Some(Utc::now());
                p.updated_at = Utc::now();
                n += 1;
            }
        }
        {
            let mut reviews = self.admission_reviews.write();
            for review in reviews.iter_mut() {
                if review.tier.eq_ignore_ascii_case("F")
                    && review.tier_since.is_some_and(|t| t <= cutoff)
                {
                    review.tier = "E".to_string();
                    review.tier_since = Some(Utc::now());
                    review.updated_at = Some(Utc::now());
                }
            }
        }
        Ok(n)
    }

    async fn set_peer_nsfw(&self, peer_id: i64, is_nsfw: bool) -> Result<bool> {
        let Some(mut p) = self.peers.get_mut(&peer_id) else {
            return Ok(false);
        };
        p.is_nsfw = is_nsfw;
        Ok(true)
    }

    async fn set_peer_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool> {
        if !self.peers.contains_key(&peer_id) {
            return Ok(false);
        }
        self.peer_categories.insert(peer_id, category_id);
        Ok(true)
    }

    async fn set_peer_type(&self, peer_id: i64, peer_type: &str) -> Result<bool> {
        let Some(mut p) = self.peers.get_mut(&peer_id) else {
            return Ok(false);
        };
        p.peer_type = peer_type.to_string();
        Ok(true)
    }

    async fn set_peer_hot_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool> {
        if !self.peers.contains_key(&peer_id) {
            return Ok(false);
        }
        self.peer_hot_categories.insert(peer_id, category_id);
        Ok(true)
    }

    async fn find_peer_by_username(&self, username: &str) -> Result<Option<TgPeer>> {
        let uname = username.trim_start_matches('@').to_ascii_lowercase();
        Ok(self
            .peers
            .iter()
            .find(|p| p.username.as_deref().map(|u| u.to_ascii_lowercase()) == Some(uname.clone()))
            .map(|p| p.clone()))
    }

    async fn peer_content_stats(&self) -> Result<HashMap<i64, ContentStats>> {
        let mut out: HashMap<i64, (ContentStats, f64, f64)> = HashMap::new();
        for e in self.docs.iter() {
            let d = e.value();
            let (s, views, mature_views) = out.entry(d.peer_id).or_insert_with(|| (ContentStats::default(), 0.0, 0.0));
            s.impressions += d.impressions;
            s.clicks += d.clicks;
            if matches!(d.doc_kind, DocKind::Channel | DocKind::Group) {
                continue;
            }
            s.posts += 1;
            if d.body.chars().count() >= 30 || matches!(d.doc_kind, DocKind::Video | DocKind::Photo | DocKind::File | DocKind::Audio | DocKind::Article) {
                s.substantive += 1;
            }
            s.last_post = s.last_post.max(Some(d.published_at));
            *views += d.views.max(0) as f64;
            if d.indexed_at - d.published_at >= chrono::Duration::hours(24) {
                s.mature_posts += 1;
                *mature_views += d.views.max(0) as f64;
            }
        }
        Ok(out
            .into_iter()
            .map(|(id, (mut s, views, mature_views))| {
                s.avg_post_views = views / s.posts.max(1) as f64;
                s.mature_avg_views = mature_views / s.mature_posts.max(1) as f64;
                (id, s)
            })
            .collect())
    }

    async fn peer_document_stats(
        &self,
        peer_ids: Option<&[i64]>,
    ) -> Result<HashMap<i64, PeerDocumentStats>> {
        if peer_ids.is_some_and(|ids| ids.is_empty()) {
            return Ok(HashMap::new());
        }
        let wanted: Option<HashSet<i64>> = peer_ids.map(|ids| ids.iter().copied().collect());
        let mut out: HashMap<i64, PeerDocumentStats> = HashMap::new();
        for entry in self.docs.iter() {
            let d = entry.value();
            if wanted.as_ref().is_some_and(|set| !set.contains(&d.peer_id)) {
                continue;
            }
            let stats = out.entry(d.peer_id).or_default();
            if d.status == PEER_STATUS_INDEXED {
                stats.indexed_docs += 1;
                if !matches!(d.doc_kind, DocKind::Channel | DocKind::Group) {
                    let newer = match stats.latest_post_at {
                        None => true,
                        Some(prev) => {
                            d.published_at > prev
                                || (d.published_at == prev
                                    && d.message_id.unwrap_or(i64::MIN)
                                        > stats.latest_message_id.unwrap_or(i64::MIN))
                        }
                    };
                    if newer {
                        stats.latest_post_at = Some(d.published_at);
                        stats.latest_message_id = d.message_id;
                    }
                }
            } else {
                stats.hidden_docs += 1;
            }
        }
        Ok(out)
    }

    async fn peer_first_indexed(&self, peer_ids: &[i64]) -> Result<HashMap<i64, DateTime<Utc>>> {
        let wanted: std::collections::HashSet<i64> = peer_ids.iter().copied().collect();
        let mut out: HashMap<i64, DateTime<Utc>> = HashMap::new();
        for e in self.docs.iter() {
            let d = e.value();
            if !wanted.contains(&d.peer_id) {
                continue;
            }
            out.entry(d.peer_id)
                .and_modify(|cur| {
                    if d.indexed_at < *cur {
                        *cur = d.indexed_at;
                    }
                })
                .or_insert(d.indexed_at);
        }
        Ok(out)
    }

    async fn update_peer_quality(&self, updates: &[(i64, f64)]) -> Result<()> {
        for (id, q) in updates {
            if let Some(mut p) = self.peers.get_mut(id) {
                p.quality_score = *q;
            }
        }
        Ok(())
    }

    async fn list_documents_by_simhash(&self, simhash: u64) -> Result<Vec<IndexedDocument>> {
        Ok(self
            .docs
            .iter()
            .filter(|e| e.simhash == simhash && !matches!(e.doc_kind, DocKind::Channel | DocKind::Group))
            .map(|e| e.value().clone())
            .collect())
    }

    async fn cross_posted_simhashes(&self, min_peers: usize) -> Result<Vec<u64>> {
        let mut peers: HashMap<u64, std::collections::HashSet<i64>> = HashMap::new();
        for e in self.docs.iter() {
            if e.simhash != 0 && !matches!(e.doc_kind, DocKind::Channel | DocKind::Group) {
                peers.entry(e.simhash).or_default().insert(e.peer_id);
            }
        }
        Ok(peers.into_iter().filter(|(_, p)| p.len() >= min_peers).map(|(h, _)| h).collect())
    }

    async fn find_peers_by_title(&self, title: &str) -> Result<Vec<TgPeer>> {
        Ok(self.peers.iter().filter(|p| p.title == title).take(20).map(|p| p.clone()).collect())
    }

    async fn record_peer_review(&self, r: &PeerReview) -> Result<()> {
        let mut r = r.clone();
        r.reviewed_at = Utc::now();
        self.peer_reviews.insert(r.peer_id, r);
        Ok(())
    }

    async fn get_peer_review(&self, peer_id: i64) -> Result<Option<PeerReview>> {
        Ok(self.peer_reviews.get(&peer_id).map(|r| r.clone()))
    }

    async fn list_peer_document_ids(&self, peer_id: i64) -> Result<Vec<String>> {
        Ok(self
            .docs
            .iter()
            .filter(|d| d.peer_id == peer_id)
            .map(|d| d.doc_id.clone())
            .collect())
    }

    async fn delete_documents(&self, doc_ids: &[String]) -> Result<usize> {
        Ok(doc_ids.iter().filter(|id| self.docs.remove(*id).is_some()).count())
    }

    async fn search_peers_admin(
        &self,
        query: Option<&str>,
        status: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<PeerAdminView>> {
        let q = query
            .map(|q| q.trim().trim_start_matches('@').to_lowercase())
            .filter(|q| !q.is_empty());
        let mut peers: Vec<TgPeer> = self
            .peers
            .iter()
            .filter(|p| status.map(|s| p.status == s).unwrap_or(true))
            .filter(|p| match &q {
                None => true,
                Some(q) => {
                    p.title.to_lowercase().contains(q.as_str())
                        || p.username.as_deref().map(|u| u.to_lowercase().contains(q.as_str())).unwrap_or(false)
                        || p.id.to_string() == *q
                }
            })
            .map(|p| p.clone())
            .collect();
        peers.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(peers
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|peer| {
                let doc_count = self.docs.iter().filter(|d| d.peer_id == peer.id).count() as i64;
                let category_id = self.peer_categories.get(&peer.id).and_then(|v| *v);
                let hot_category_id = self.peer_hot_categories.get(&peer.id).and_then(|v| *v);
                let review = self.peer_reviews.get(&peer.id).map(|r| r.clone());
                PeerAdminView { peer, doc_count,
                    category_id,
                    hot_category_id, review }
            })
            .collect())
    }

}
