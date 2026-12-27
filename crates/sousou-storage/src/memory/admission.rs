//! `admission` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl AdmissionStore for MemoryStorage {
    async fn upsert_admission_review(&self, review: &AdmissionReview) -> Result<AdmissionReview> {
        let now = Utc::now();
        let mut rows = self.admission_reviews.write();
        if let Some(existing) = rows.iter_mut().find(|r| r.chat_id == review.chat_id) {
            existing.chat_username = review.chat_username.clone();
            existing.chat_title = review.chat_title.clone();
            existing.kind = review.kind.clone();
            existing.origin = if review.origin.trim().is_empty() { "user_submit".to_string() } else { review.origin.clone() };
            existing.submitted_by = review.submitted_by;
            existing.member_count = review.member_count;
            existing.bot_admin = review.bot_admin;
            existing.flow_status = if review.flow_status.trim().is_empty() { "pending_review".to_string() } else { review.flow_status.clone() };
            existing.tier = review.tier.trim().to_ascii_uppercase();
            existing.tier_since = review.tier_since;
            existing.review_note = review.review_note.clone();
            existing.reviewed_by = review.reviewed_by;
            existing.reviewed_at = review.reviewed_at;
            existing.source_bot_username = review.source_bot_username.clone();
            existing.ai_result = review.ai_result.clone();
            existing.human_result = review.human_result.clone();
            existing.snapshot = review.snapshot.clone();
            existing.updated_at = Some(now);
            if existing.created_at.is_none() {
                existing.created_at = Some(now);
            }
            return Ok(existing.clone());
        }
        let row = AdmissionReview {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            chat_id: review.chat_id,
            chat_username: review.chat_username.clone(),
            chat_title: review.chat_title.clone(),
            kind: review.kind.clone(),
            origin: if review.origin.trim().is_empty() { "user_submit".to_string() } else { review.origin.clone() },
            submitted_by: review.submitted_by,
            member_count: review.member_count,
            bot_admin: review.bot_admin,
            flow_status: if review.flow_status.trim().is_empty() { "pending_review".to_string() } else { review.flow_status.clone() },
            tier: review.tier.trim().to_ascii_uppercase(),
            tier_since: review.tier_since,
            review_note: review.review_note.clone(),
            reviewed_by: review.reviewed_by,
            reviewed_at: review.reviewed_at,
            created_at: Some(now),
            updated_at: Some(now),
            source_bot_username: review.source_bot_username.clone(),
            ai_result: review.ai_result.clone(),
            human_result: review.human_result.clone(),
            snapshot: review.snapshot.clone(),
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn get_admission_review(&self, id: i64) -> Result<Option<AdmissionReview>> {
        Ok(self.admission_reviews.read().iter().find(|r| r.id == id).cloned())
    }

    async fn get_admission_review_by_chat(&self, chat_id: i64) -> Result<Option<AdmissionReview>> {
        Ok(self.admission_reviews.read().iter().find(|r| r.chat_id == chat_id).cloned())
    }

    async fn list_admission_reviews(
        &self,
        status: Option<&str>,
        kind: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AdmissionReview>> {
        let mut rows: Vec<AdmissionReview> = self
            .admission_reviews
            .read()
            .iter()
            .filter(|r| status.is_none_or(|s| r.flow_status == s || r.tier.eq_ignore_ascii_case(s)))
            .filter(|r| kind.is_none_or(|k| r.kind == k))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

    async fn review_admission(
        &self,
        id: i64,
        flow_status: &str,
        tier: &str,
        note: &str,
        reviewed_by: i64,
        human_result: Option<&serde_json::Value>,
    ) -> Result<Option<AdmissionReview>> {
        let mut rows = self.admission_reviews.write();
        let Some(row) = rows.iter_mut().find(|r| r.id == id) else {
            return Ok(None);
        };
        row.flow_status = flow_status.to_string();
        row.tier = tier.trim().to_ascii_uppercase();
        row.tier_since = if row.tier.is_empty() { None } else { Some(Utc::now()) };
        row.review_note = note.to_string();
        row.reviewed_by = Some(reviewed_by);
        row.reviewed_at = Some(Utc::now());
        if let Some(h) = human_result {
            row.human_result = h.clone();
        }
        row.updated_at = Some(Utc::now());
        Ok(Some(row.clone()))
    }

    async fn peer_window_stats(
        &self,
        peer_ids: &[i64],
        days: i32,
    ) -> Result<HashMap<i64, PeerWindowStats>> {
        let since = Utc::now() - chrono::Duration::days(days as i64);
        let mut out: HashMap<i64, PeerWindowStats> = HashMap::new();
        for doc in self.docs.iter() {
            if !peer_ids.contains(&doc.peer_id) || doc.published_at < since {
                continue;
            }
            let entry = out.entry(doc.peer_id).or_insert_with(|| PeerWindowStats {
                peer_id: doc.peer_id,
                ..Default::default()
            });
            entry.posts += 1;
            entry.views += doc.views as i64;
            entry.forwards += doc.forwards as i64;
            entry.replies += doc.replies as i64;
        }
        // PG 侧会按 source_group_id 从 search_logs 数 searches；memory 之前漏了这一段。
        for l in self.search_logs.read().iter() {
            let Some(peer_id) = l.source_group_id else { continue };
            if !peer_ids.contains(&peer_id) || l.at < since {
                continue;
            }
            out.entry(peer_id)
                .or_insert_with(|| PeerWindowStats { peer_id, ..Default::default() })
                .searches += 1;
        }
        Ok(out)
    }

    async fn peer_daily_stats(
        &self,
        peer_ids: &[i64],
        days: i32,
    ) -> Result<HashMap<i64, Vec<PeerDayStats>>> {
        let since = Utc::now() - chrono::Duration::days(days as i64);
        let mut out: HashMap<i64, std::collections::BTreeMap<chrono::NaiveDate, PeerDayStats>> =
            HashMap::new();
        // 日桶按北京时间切（与 PG 的 `AT TIME ZONE 'Asia/Shanghai'` 对齐），不是 UTC 自然日。
        for doc in self.docs.iter() {
            if !peer_ids.contains(&doc.peer_id) || doc.published_at < since {
                continue;
            }
            let day = beijing_day(doc.published_at);
            let entry = out
                .entry(doc.peer_id)
                .or_default()
                .entry(day)
                .or_insert_with(|| PeerDayStats {
                    day,
                    ..Default::default()
                });
            entry.posts += 1;
            entry.views += doc.views as i64;
            entry.forwards += doc.forwards as i64;
            entry.replies += doc.replies as i64;
        }
        // PG 侧还会从 search_logs 按 source_group_id 数 searches；memory 之前漏了这一段，
        // 导致同一份数据在内存后端永远为 0（双后端结果不一致）。
        for l in self.search_logs.read().iter() {
            let Some(peer_id) = l.source_group_id else { continue };
            if !peer_ids.contains(&peer_id) || l.at < since {
                continue;
            }
            let day = beijing_day(l.at);
            out.entry(peer_id)
                .or_default()
                .entry(day)
                .or_insert_with(|| PeerDayStats {
                    day,
                    ..Default::default()
                })
                .searches += 1;
        }
        Ok(out
            .into_iter()
            .map(|(peer_id, days)| (peer_id, days.into_values().collect()))
            .collect())
    }

    async fn list_documents_admin(
        &self,
        kinds: &[DocKind],
        limit: usize,
        offset: usize,
    ) -> Result<Vec<IndexedDocument>> {
        let mut rows: Vec<IndexedDocument> = self
            .docs
            .iter()
            .filter(|d| kinds.is_empty() || kinds.contains(&d.value().doc_kind))
            .map(|d| d.value().clone())
            .collect();
        rows.sort_by(|a, b| b.indexed_at.cmp(&a.indexed_at).then(b.doc_id.cmp(&a.doc_id)));
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

}
