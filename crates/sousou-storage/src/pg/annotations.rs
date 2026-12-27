//! `annotations` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl AnnotationsStore for PostgresRedisStorage {
    #[allow(clippy::too_many_arguments)]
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
        let query_norm = normalize_keyword(query);
        let _ = sqlx::query(
            "INSERT INTO search_logs (tg_user_id, source_group_id, bot_username, query_raw, query_norm, category, result_count, latency_ms, source_chat_type, branch, bot_profile, section, result_source, search_task_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14) ON CONFLICT DO NOTHING",
        )
        .bind(tg_user_id)
        .bind(source_group_id)
        .bind(bot_username)
        .bind(query)
        .bind(&query_norm)
        .bind(category)
        .bind(result_count as i32)
        .bind(latency_ms as i32)
        .bind(chat_type)
        .bind(branch)
        .bind(bot_profile)
        .bind(section)
        .bind(result_source)
        .bind(search_task_id)
        .execute(&self.pg)
        .await;
        Ok(())
    }

    async fn put_query_token(&self, token: &str, query: &str) -> Result<()> {
        let mut conn = self.redis.clone();
        let _: () = conn
            .set_ex(format!("sousou:qtok:{token}"), query, 30 * 24 * 3600)
            .await
            .map_err(|e| SousouError::Storage(format!("redis set query token failed: {e}")))?;
        Ok(())
    }

    async fn get_query_token(&self, token: &str) -> Result<Option<String>> {
        let mut conn = self.redis.clone();
        conn.get(format!("sousou:qtok:{token}"))
            .await
            .map_err(|e| SousouError::Storage(format!("redis get query token failed: {e}")))
    }

    async fn delete_query_token(&self, token: &str) -> Result<()> {
        // 交互令牌一次性消费：DEL 掉与 put_query_token 相同的键，后续点击查不到。
        let mut conn = self.redis.clone();
        let _: i64 = redis::cmd("DEL")
            .arg(format!("sousou:qtok:{token}"))
            .query_async(&mut conn)
            .await
            .map_err(|e| SousouError::Storage(format!("redis del query token failed: {e}")))?;
        Ok(())
    }

    async fn upsert_annotations(&self, annotations: &[Annotation]) -> Result<usize> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut written = 0usize;
        for item in annotations {
            if item.key.trim().is_empty() || item.subject_id.trim().is_empty() {
                continue;
            }
            let value = serde_json::to_value(&item.value).unwrap_or(serde_json::Value::Null);
            let existing_rows = sqlx::query(
                "SELECT id, value, confidence, source, source_version, evidence FROM annotations \
                 WHERE subject_type = $1 AND subject_id = $2 AND key = $3 AND status = 'active' FOR UPDATE",
            )
            .bind(item.subject_type.as_str())
            .bind(&item.subject_id)
            .bind(&item.key)
            .fetch_all(&mut *tx)
            .await
            .map_err(db_err)?;
            let existing: Vec<(i64, Annotation)> = existing_rows
                .into_iter()
                .map(|row| {
                    let id: i64 = row.get("id");
                    let raw_value: serde_json::Value = row.get("value");
                    let value = serde_json::from_value::<AnnotationValue>(raw_value)
                        .unwrap_or_else(|_| AnnotationValue::Text(String::new()));
                    (
                        id,
                        Annotation {
                            id,
                            subject_type: item.subject_type,
                            subject_id: item.subject_id.clone(),
                            key: item.key.clone(),
                            value,
                            confidence: row.get("confidence"),
                            source: AnnotationSource::from_str(&row.get::<String, _>("source"))
                                .unwrap_or(AnnotationSource::Rule),
                            source_version: row.get("source_version"),
                            evidence: row.get("evidence"),
                            status: AnnotationStatus::Active,
                            created_at: None,
                            updated_at: None,
                            expires_at: None,
                        },
                    )
                })
                .collect();
            if existing.iter().any(|(_, r)| {
                r.value == item.value
                    && r.source == item.source
                    && r.source_version == item.source_version
                    && r.evidence == item.evidence
                    && (r.confidence - item.confidence).abs() < f64::EPSILON
            }) {
                continue;
            }
            // 来源优先级守卫：低优先级不得覆盖高优先级 active；硬红线按 can_supersede 保护。
            if !existing.is_empty() && !existing.iter().all(|(_, r)| can_supersede(item, r)) {
                continue;
            }
            for (id, _) in &existing {
                sqlx::query("UPDATE annotations SET status = 'superseded', updated_at = NOW() WHERE id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
            }
            sqlx::query(
                "INSERT INTO annotations \
                 (subject_type, subject_id, key, value, confidence, source, source_version, evidence, status, created_at, updated_at, expires_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'active', NOW(), NOW(), $9)",
            )
            .bind(item.subject_type.as_str())
            .bind(&item.subject_id)
            .bind(&item.key)
            .bind(&value)
            .bind(item.confidence.clamp(0.0, 1.0))
            .bind(item.source.as_str())
            .bind(&item.source_version)
            .bind(&item.evidence)
            .bind(item.expires_at)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            written += 1;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(written)
    }

    async fn retire_annotations_except(
        &self,
        subject_type: &str,
        subject_id: &str,
        source: AnnotationSource,
        keep_keys: &[String],
    ) -> Result<usize> {
        let result = sqlx::query(
            "UPDATE annotations SET status = 'retired', updated_at = NOW() \
             WHERE subject_type = $1 AND subject_id = $2 AND source = $3 AND status = 'active' \
             AND NOT (key = ANY($4))",
        )
        .bind(subject_type)
        .bind(subject_id)
        .bind(source.as_str())
        .bind(keep_keys)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() as usize)
    }

    async fn list_annotations(&self, subject_type: &str, subject_id: &str) -> Result<Vec<Annotation>> {
        let rows = sqlx::query(
            "SELECT * FROM annotations WHERE subject_type = $1 AND subject_id = $2 AND status = 'active' ORDER BY key ASC",
        )
        .bind(subject_type)
        .bind(subject_id)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let raw_value: serde_json::Value = r.get("value");
                let value = serde_json::from_value::<AnnotationValue>(raw_value)
                    .unwrap_or_else(|_| AnnotationValue::Text(String::new()));
                Annotation {
                    id: r.get("id"),
                    subject_type: SubjectType::from_str(&r.get::<String, _>("subject_type"))
                        .unwrap_or(SubjectType::Content),
                    subject_id: r.get("subject_id"),
                    key: r.get("key"),
                    value,
                    confidence: r.get("confidence"),
                    source: AnnotationSource::from_str(&r.get::<String, _>("source"))
                        .unwrap_or(AnnotationSource::Rule),
                    source_version: r.get("source_version"),
                    evidence: r.get("evidence"),
                    status: AnnotationStatus::from_str(&r.get::<String, _>("status"))
                        .unwrap_or(AnnotationStatus::Active),
                    created_at: Some(r.get("created_at")),
                    updated_at: Some(r.get("updated_at")),
                    expires_at: r.get("expires_at"),
                }
            })
            .collect())
    }

    async fn get_metrics(&self) -> Result<SystemMetrics> {
        let peers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tg_peers")
            .fetch_one(&self.pg)
            .await
            .unwrap_or(0);
        let docs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM indexed_documents")
            .fetch_one(&self.pg)
            .await
            .unwrap_or(0);
        let videos: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM indexed_documents WHERE doc_kind = 'video'")
                .fetch_one(&self.pg)
                .await
                .unwrap_or(0);
        let queued: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM crawl_submissions WHERE state = 'queued'")
                .fetch_one(&self.pg)
                .await
                .unwrap_or(0);
        let accounts: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM crawler_accounts WHERE status = 'healthy'")
                .fetch_one(&self.pg)
                .await
                .unwrap_or(0);
        let ads: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ad_campaigns WHERE is_active = TRUE")
                .fetch_one(&self.pg)
                .await
                .unwrap_or(0);
        // 北京时间自然日（UTC+8）当天零点起算，与 memory 侧口径一致。
        let queries: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM search_logs \
             WHERE created_at >= (date_trunc('day', NOW() AT TIME ZONE 'Asia/Shanghai')) AT TIME ZONE 'Asia/Shanghai'",
        )
        .fetch_one(&self.pg)
        .await
        .unwrap_or(0);

        let states = sqlx::query("SELECT state, COUNT(*) AS n FROM crawl_submissions GROUP BY state")
            .fetch_all(&self.pg)
            .await
            .unwrap_or_default();
        let count_state = |state: &str| -> usize {
            states
                .iter()
                .find(|r| r.try_get::<String, _>("state").ok().as_deref() == Some(state))
                .and_then(|r| r.try_get::<i64, _>("n").ok())
                .unwrap_or(0) as usize
        };
        let ingest = sqlx::query("SELECT value FROM app_settings WHERE key = $1")
            .bind(INGEST_METRICS_SETTING_KEY)
            .fetch_optional(&self.pg)
            .await
            .ok()
            .flatten()
            .and_then(|r| r.try_get::<serde_json::Value, _>("value").ok())
            .and_then(|v| serde_json::from_value::<IngestMetrics>(v).ok())
            .unwrap_or_default();
        let active_publish_lock = self.get_publish_lock(PUBLISH_LOCK_KEY_LEXICAL).await.ok().flatten();
        let se_rows = sqlx::query(
            "SELECT state, COUNT(*)::bigint AS n, \
                    COALESCE(SUM(CASE WHEN attempts > 1 THEN 1 ELSE 0 END), 0)::bigint AS retried \
             FROM bot_jobs WHERE job_kind = $1 GROUP BY state",
        )
        .bind(SIDE_EFFECT_JOB_KIND)
        .fetch_all(&self.pg)
        .await
        .unwrap_or_default();
        let se_count = |state: &str| -> usize {
            se_rows
                .iter()
                .find(|r| r.try_get::<String, _>("state").ok().as_deref() == Some(state))
                .and_then(|r| r.try_get::<i64, _>("n").ok())
                .unwrap_or(0)
                .max(0) as usize
        };
        let se_retried = se_rows
            .iter()
            .filter_map(|r| r.try_get::<i64, _>("retried").ok())
            .sum::<i64>()
            .max(0) as usize;
        let se_last_error: String = sqlx::query_scalar(
            "SELECT COALESCE((SELECT last_error FROM bot_jobs \
             WHERE job_kind = $1 AND last_error <> '' ORDER BY updated_at DESC LIMIT 1), '')",
        )
        .bind(SIDE_EFFECT_JOB_KIND)
        .fetch_one(&self.pg)
        .await
        .unwrap_or_default();
        Ok(SystemMetrics {
            adapter_health: self.list_adapter_health().await?,
            total_peers: peers as usize,
            total_documents: docs as usize,
            total_videos: videos as usize,
            queued_crawl_tasks: queued as usize,
            healthy_crawler_accounts: accounts as usize,
            active_ad_campaigns: ads as usize,
            queries_today: queries as u64,
            crawl_indexed: count_state("indexed"),
            crawl_rejected: count_state("rejected"),
            crawl_failed: count_state("failed"),
            active_publish_lock,
            ingest,
            side_effect: SideEffectMetrics {
                queued: se_count("queued"),
                processing: se_count("processing"),
                done: se_count("done"),
                failed: se_count("failed"),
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
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM search_logs \
             WHERE created_at >= $1 AND created_at < $2 AND query_norm = $3",
        )
        .bind(from)
        .bind(to)
        .bind(needle)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(count)
    }

    async fn hot_keywords(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<(String, i64)>> {
        let rows = sqlx::query(
            "SELECT CASE WHEN query_norm <> '' THEN query_norm ELSE lower(btrim(query_raw)) END AS kw,
                    COUNT(*)::bigint AS n
             FROM search_logs
             WHERE created_at >= $1 AND created_at < $2 AND btrim(query_raw) <> ''
             GROUP BY 1 ORDER BY n DESC, kw ASC LIMIT $3",
        )
        .bind(from)
        .bind(to)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(|r| (r.get::<String, _>("kw"), r.get::<i64, _>("n"))).collect())
    }

    async fn search_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<SearchTermCount>> {
        let rows = sqlx::query(
            "SELECT CASE WHEN query_norm <> '' THEN query_norm ELSE lower(btrim(query_raw)) END AS term, \
                    COUNT(*)::bigint AS searches, \
                    COUNT(*) FILTER (WHERE result_count = 0)::bigint AS zero_results \
             FROM search_logs \
             WHERE created_at >= $1 AND created_at < $2 AND btrim(query_raw) <> '' \
             GROUP BY 1 ORDER BY 1",
        )
        .bind(from)
        .bind(to)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|row| SearchTermCount {
                term: row.get("term"),
                searches: row.get::<i64, _>("searches").max(0) as u64,
                zero_results: row.get::<i64, _>("zero_results").max(0) as u64,
            })
            .collect())
    }

    async fn content_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        groups: &[ContentTermGroupQuery],
    ) -> Result<ContentTermCounts> {
        let totals = sqlx::query(
            "SELECT COUNT(*)::bigint AS total_docs, \
                    COUNT(DISTINCT peer_id) FILTER (WHERE peer_id IS NOT NULL AND peer_id <> 0) AS total_peers \
             FROM indexed_documents \
             WHERE status = 'indexed' AND doc_kind NOT IN ('channel', 'group') \
               AND published_at >= $1 AND published_at < $2",
        )
        .bind(from)
        .bind(to)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        let total_docs = totals.try_get::<i64, _>("total_docs").unwrap_or(0).max(0) as u64;
        let total_peers = totals.try_get::<i64, _>("total_peers").unwrap_or(0).max(0) as u64;

        let mut group_ids: Vec<String> = Vec::new();
        let mut terms: Vec<String> = Vec::new();
        for group in groups {
            let mut seen: Vec<String> = Vec::new();
            for term in &group.terms {
                let normalized = normalize_keyword(term);
                if !normalized.is_empty() && !seen.contains(&normalized) {
                    seen.push(normalized.clone());
                    group_ids.push(group.group_id.clone());
                    terms.push(normalized);
                }
            }
        }
        let mut found: HashMap<String, (u64, u64)> = HashMap::new();
        if !group_ids.is_empty() {
            let rows = sqlx::query(
                "WITH term_rows AS ( \
                    SELECT * FROM UNNEST($3::text[], $4::text[]) AS t(group_id, term) \
                 ) \
                 SELECT t.group_id, \
                        COUNT(DISTINCT d.doc_id) AS matched_docs, \
                        COUNT(DISTINCT d.peer_id) FILTER (WHERE d.peer_id IS NOT NULL AND d.peer_id <> 0) AS matched_peers \
                 FROM indexed_documents d \
                 JOIN term_rows t ON STRPOS(LOWER(d.title || ' ' || d.body), t.term) > 0 \
                 WHERE d.status = 'indexed' AND d.doc_kind NOT IN ('channel', 'group') \
                   AND d.published_at >= $1 AND d.published_at < $2 \
                 GROUP BY t.group_id",
            )
            .bind(from)
            .bind(to)
            .bind(&group_ids)
            .bind(&terms)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
            for row in rows {
                found.insert(
                    row.get("group_id"),
                    (
                        row.try_get::<i64, _>("matched_docs").unwrap_or(0).max(0) as u64,
                        row.try_get::<i64, _>("matched_peers").unwrap_or(0).max(0) as u64,
                    ),
                );
            }
        }
        let groups = groups
            .iter()
            .map(|group| {
                let (matched_docs, matched_peers) =
                    found.get(&group.group_id).copied().unwrap_or((0, 0));
                ContentTermMatchCount {
                    group_id: group.group_id.clone(),
                    matched_docs,
                    matched_peers,
                }
            })
            .collect();
        Ok(ContentTermCounts {
            total_docs,
            total_peers,
            groups,
        })
    }

}
