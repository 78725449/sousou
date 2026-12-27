//! `annotations` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl AnnotationsStore for MemoryStorage {
    async fn record_search_log_ext(
        &self,
        tg_user_id: Option<i64>,
        source_group_id: Option<i64>,
        bot_username: &str,
        query: &str,
        category: &str,
        result_count: usize,
        latency_ms: u64,
        chat_type: &str,
        branch: &str,
        bot_profile: &str,
        section: &str,
        result_source: &str,
        search_task_id: Option<i64>,
    ) -> Result<()> {
        // M-9：这 7 个字段曾经全部被 `_` 前缀丢掉（memory 后端静默丢列），现在真正写入。
        self.push_memory_search_log_ext(
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            search_task_id,
            MemSearchLogExt {
                source_group_id,
                category: category.to_string(),
                chat_type: chat_type.to_string(),
                branch: branch.to_string(),
                bot_profile: bot_profile.to_string(),
                section: section.to_string(),
                result_source: result_source.to_string(),
            },
        );
        Ok(())
    }

    async fn put_query_token(&self, token: &str, query: &str) -> Result<()> {
        self.settings.insert(format!("qtok:{token}"), serde_json::Value::String(query.to_string()));
        Ok(())
    }

    async fn get_query_token(&self, token: &str) -> Result<Option<String>> {
        Ok(self
            .settings
            .get(&format!("qtok:{token}"))
            .and_then(|v| v.as_str().map(str::to_string)))
    }

    async fn delete_query_token(&self, token: &str) -> Result<()> {
        // 交互令牌一次性消费：命中即从同一 `settings` map 移除，重复点击必然查不到。
        self.settings.remove(&format!("qtok:{token}"));
        Ok(())
    }

    async fn upsert_annotations(&self, annotations: &[Annotation]) -> Result<usize> {
        let now = Utc::now();
        let mut rows = self.annotations.write();
        let mut next_id = rows.iter().map(|r| r.id).max().unwrap_or(0);
        let mut written = 0usize;
        for item in annotations {
            if item.key.trim().is_empty() || item.subject_id.trim().is_empty() {
                continue;
            }
            let active: Vec<(usize, Annotation)> = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    r.status == AnnotationStatus::Active
                        && r.subject_type == item.subject_type
                        && r.subject_id == item.subject_id
                        && r.key == item.key
                })
                .map(|(i, r)| (i, r.clone()))
                .collect();
            if active.iter().any(|(_, r)| {
                r.value == item.value
                    && r.source == item.source
                    && r.source_version == item.source_version
                    && r.evidence == item.evidence
                    && (r.confidence - item.confidence).abs() < f64::EPSILON
            }) {
                continue;
            }
            // 来源优先级守卫：低优先级不得覆盖高优先级 active；硬红线按 can_supersede 保护。
            if !active.is_empty() && !active.iter().all(|(_, r)| can_supersede(item, r)) {
                continue;
            }
            for (i, _) in &active {
                rows[*i].status = AnnotationStatus::Superseded;
                rows[*i].updated_at = Some(now);
            }
            next_id += 1;
            let mut row = item.clone();
            row.id = next_id;
            row.status = AnnotationStatus::Active;
            row.created_at = Some(now);
            row.updated_at = Some(now);
            rows.push(row);
            written += 1;
        }
        Ok(written)
    }

    async fn list_annotations(&self, subject_type: &str, subject_id: &str) -> Result<Vec<Annotation>> {
        let mut rows: Vec<Annotation> = self
            .annotations
            .read()
            .iter()
            .filter(|r| {
                r.status == AnnotationStatus::Active
                    && r.subject_type.as_str() == subject_type
                    && r.subject_id == subject_id
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(rows)
    }

    async fn retire_annotations_except(
        &self,
        subject_type: &str,
        subject_id: &str,
        source: AnnotationSource,
        keep_keys: &[String],
    ) -> Result<usize> {
        let now = Utc::now();
        let keep: HashSet<&str> = keep_keys.iter().map(String::as_str).collect();
        let mut rows = self.annotations.write();
        let mut retired = 0usize;
        for row in rows.iter_mut() {
            if row.status == AnnotationStatus::Active
                && row.subject_type.as_str() == subject_type
                && row.subject_id == subject_id
                && row.source == source
                && !keep.contains(row.key.as_str())
            {
                row.status = AnnotationStatus::Retired;
                row.updated_at = Some(now);
                retired += 1;
            }
        }
        Ok(retired)
    }

    async fn get_metrics(&self) -> Result<SystemMetrics> {
        let total_videos = self
            .docs
            .iter()
            .filter(|d| d.value().doc_kind == DocKind::Video)
            .count();
        let queued = self
            .crawl_queue
            .read()
            .iter()
            .filter(|x| x.state == "queued")
            .count();
        let healthy_accounts = self
            .accounts
            .iter()
            .filter(|a| a.value().status == "healthy")
            .count();
        let active_ads = self.ads.iter().filter(|a| a.value().is_active).count();

        let (crawl_indexed, crawl_rejected, crawl_failed) = {
            let q = self.crawl_queue.read();
            let count = |state: &str| q.iter().filter(|x| x.state == state).count();
            (count("indexed"), count("rejected"), count("failed"))
        };
        let ingest = self.ingest_metrics.lock().clone();
        let active_publish_lock = self.get_publish_lock(PUBLISH_LOCK_KEY_LEXICAL).await?;
        let (mut se_queued, mut se_processing, mut se_done, mut se_failed, mut se_retried) =
            (0usize, 0usize, 0usize, 0usize, 0usize);
        let mut se_latest: Option<DateTime<Utc>> = None;
        let mut se_last_error = String::new();
        for job in self
            .bot_jobs
            .read()
            .iter()
            .filter(|j| j.job_kind == SIDE_EFFECT_JOB_KIND)
        {
            match job.state.as_str() {
                "queued" => se_queued += 1,
                "processing" => se_processing += 1,
                "done" => se_done += 1,
                "failed" => se_failed += 1,
                _ => {}
            }
            if job.attempts > 1 {
                se_retried += 1;
            }
            if !job.last_error.trim().is_empty() {
                let at = job
                    .updated_at
                    .as_ref()
                    .or(job.created_at.as_ref())
                    .cloned()
                    .unwrap_or_else(Utc::now);
                if se_latest.as_ref().map_or(true, |prev| at >= *prev) {
                    se_latest = Some(at);
                    se_last_error = job.last_error.clone();
                }
            }
        }
        let mut adapter_health: Vec<AdapterHealth> =
            self.adapter_health.read().values().cloned().collect();
        adapter_health.sort_by(|a, b| a.adapter_key.cmp(&b.adapter_key));
        Ok(SystemMetrics {
            adapter_health,
            total_peers: self.peers.len(),
            total_documents: self.docs.len(),
            total_videos,
            queued_crawl_tasks: queued,
            healthy_crawler_accounts: healthy_accounts,
            active_ad_campaigns: active_ads,
            queries_today: {
                // 北京自然日当天计数；日期不是今天就当作 0（跨天未重置时）。
                let q = self.queries_today.lock();
                if q.0 == beijing_day(Utc::now()) {
                    q.1
                } else {
                    0
                }
            },
            crawl_indexed,
            crawl_rejected,
            crawl_failed,
            active_publish_lock,
            ingest,
            side_effect: SideEffectMetrics {
                queued: se_queued,
                processing: se_processing,
                done: se_done,
                failed: se_failed,
                retried: se_retried,
                last_error: se_last_error,
            },
        })
    }

    async fn keyword_search_count(
        &self,
        keyword: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<i64> {
        let needle = normalize_keyword(keyword);
        if needle.is_empty() {
            return Ok(0);
        }
        Ok(self
            .search_logs
            .read()
            .iter()
            .filter(|log| log.at >= from && log.at < to && log.query_norm == needle)
            .count() as i64)
    }

    async fn hot_keywords(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<(String, i64)>> {
        let mut counts: HashMap<String, i64> = HashMap::new();
        for log in self.search_logs.read().iter() {
            if log.at >= from && log.at < to && !log.query_norm.is_empty() {
                *counts.entry(log.query_norm.clone()).or_insert(0) += 1;
            }
        }
        let mut rows: Vec<(String, i64)> = counts.into_iter().collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn search_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<SearchTermCount>> {
        let mut counts: HashMap<String, (u64, u64)> = HashMap::new();
        for log in self.search_logs.read().iter() {
            if log.at < from || log.at >= to || log.query_norm.is_empty() {
                continue;
            }
            let entry = counts.entry(log.query_norm.clone()).or_insert((0, 0));
            entry.0 += 1;
            if log.result_count == 0 {
                entry.1 += 1;
            }
        }
        let mut rows: Vec<SearchTermCount> = counts
            .into_iter()
            .map(|(term, (searches, zero_results))| SearchTermCount {
                term,
                searches,
                zero_results,
            })
            .collect();
        rows.sort_by(|a, b| a.term.cmp(&b.term));
        Ok(rows)
    }

    async fn content_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        groups: &[ContentTermGroupQuery],
    ) -> Result<ContentTermCounts> {
        let prepared: Vec<(String, Vec<String>)> = groups
            .iter()
            .map(|group| {
                let mut seen = HashSet::new();
                let terms = group
                    .terms
                    .iter()
                    .map(|term| normalize_keyword(term))
                    .filter(|term| !term.is_empty() && seen.insert(term.clone()))
                    .collect();
                (group.group_id.clone(), terms)
            })
            .collect();
        let mut total_docs = 0u64;
        let mut peers: HashSet<i64> = HashSet::new();
        let mut matched: HashMap<String, (u64, HashSet<i64>)> = prepared
            .iter()
            .map(|(id, _)| (id.clone(), (0u64, HashSet::new())))
            .collect();
        for entry in self.docs.iter() {
            let d = entry.value();
            if !d.is_indexed() || matches!(d.doc_kind, DocKind::Channel | DocKind::Group) {
                continue;
            }
            if d.published_at < from || d.published_at >= to {
                continue;
            }
            total_docs += 1;
            if d.peer_id != 0 {
                peers.insert(d.peer_id);
            }
            let text = normalize_keyword(&format!("{} {}", d.title, d.body));
            for (group_id, terms) in &prepared {
                if terms.iter().any(|term| text.contains(term)) {
                    if let Some((count, peer_set)) = matched.get_mut(group_id) {
                        *count += 1;
                        if d.peer_id != 0 {
                            peer_set.insert(d.peer_id);
                        }
                    }
                }
            }
        }
        let groups = groups
            .iter()
            .filter_map(|group| {
                matched.get(&group.group_id).map(|(count, peer_set)| {
                    ContentTermMatchCount {
                        group_id: group.group_id.clone(),
                        matched_docs: *count,
                        matched_peers: peer_set.len() as u64,
                    }
                })
            })
            .collect();
        Ok(ContentTermCounts {
            total_docs,
            total_peers: peers.len() as u64,
            groups,
        })
    }

}
