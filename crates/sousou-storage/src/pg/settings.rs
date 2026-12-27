//! `settings` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl SettingsStore for PostgresRedisStorage {
    async fn record_search_log(
        &self,
        tg_user_id: Option<i64>,
        source_group_id: Option<i64>,
        bot_username: &str,
        query: &str,
        category: &str,
        result_count: usize,
        latency_ms: u64,
        chat_type: &str,
    ) -> Result<()> {
        let query_norm = normalize_keyword(query);
        let _ = sqlx::query(
            "INSERT INTO search_logs (tg_user_id, source_group_id, bot_username, query_raw, query_norm, category, result_count, latency_ms, source_chat_type) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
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
        .execute(&self.pg)
        .await;
        Ok(())
    }

    async fn get_user_recent_queries(&self, tg_user_id: i64, limit: usize) -> Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT query_raw FROM search_logs WHERE tg_user_id = $1 ORDER BY id DESC LIMIT $2",
        )
        .bind(tg_user_id)
        .bind((limit * 2) as i64)
        .fetch_all(&self.pg)
        .await
        .unwrap_or_default();

        let mut out = Vec::new();
        for r in rows {
            let q: String = r.get("query_raw");
            if !out.contains(&q) {
                out.push(q);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    async fn list_user_traffic_events(
        &self,
        tg_user_id: i64,
        since: Option<DateTime<Utc>>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>> {
        let rows = sqlx::query(
            r#"
            SELECT * FROM traffic_events
            WHERE tg_user_id = $1
              AND ($2::timestamptz IS NULL OR COALESCE(occurred_at, received_at) >= $2)
            ORDER BY id DESC
            LIMIT $3
            "#,
        )
        .bind(tg_user_id)
        .bind(since)
        .bind(limit.clamp(1, 5000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_traffic_event).collect())
    }

    async fn get_documents_batch(&self, doc_ids: &[String]) -> Result<HashMap<String, IndexedDocument>> {
        if doc_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query("SELECT * FROM indexed_documents WHERE doc_id = ANY($1)")
            .bind(doc_ids)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| {
                let d = Self::row_to_doc(r);
                (d.doc_id.clone(), d)
            })
            .collect())
    }

    async fn get_user_preference(&self, tg_user_id: i64) -> Result<Option<UserPreference>> {
        let row = sqlx::query("SELECT * FROM user_preferences WHERE tg_user_id = $1")
            .bind(tg_user_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.map(|r| UserPreference {
            tg_user_id: r.get("tg_user_id"),
            city: r.get("city"),
            domains: r.get("domains"),
            content_types: r.get("content_types"),
            languages: r.get("languages"),
            digest_subscribed: r.get("digest_subscribed"),
            notifications_enabled: r.get("notifications_enabled"),
            updated_at: r.get("updated_at"),
        }))
    }

    async fn upsert_user_preference(&self, pref: &UserPreference) -> Result<UserPreference> {
        let row = normalize_user_preference(pref.clone());
        let saved = sqlx::query(
            r#"
            INSERT INTO user_preferences
                (tg_user_id, city, domains, content_types, languages, digest_subscribed, notifications_enabled, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, NOW())
            ON CONFLICT (tg_user_id) DO UPDATE SET
                city = EXCLUDED.city,
                domains = EXCLUDED.domains,
                content_types = EXCLUDED.content_types,
                languages = EXCLUDED.languages,
                digest_subscribed = EXCLUDED.digest_subscribed,
                notifications_enabled = EXCLUDED.notifications_enabled,
                updated_at = NOW()
            RETURNING *
            "#,
        )
        .bind(row.tg_user_id)
        .bind(&row.city)
        .bind(&row.domains)
        .bind(&row.content_types)
        .bind(&row.languages)
        .bind(row.digest_subscribed)
        .bind(row.notifications_enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(UserPreference {
            tg_user_id: saved.get("tg_user_id"),
            city: saved.get("city"),
            domains: saved.get("domains"),
            content_types: saved.get("content_types"),
            languages: saved.get("languages"),
            digest_subscribed: saved.get("digest_subscribed"),
            notifications_enabled: saved.get("notifications_enabled"),
            updated_at: saved.get("updated_at"),
        })
    }

    async fn clear_user_preference(&self, tg_user_id: i64) -> Result<()> {
        sqlx::query("DELETE FROM user_preferences WHERE tg_user_id = $1")
            .bind(tg_user_id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn get_user_session(&self, tg_user_id: i64, surface: &str) -> Result<Option<UserSession>> {
        let row = sqlx::query("SELECT * FROM user_sessions WHERE tg_user_id = $1 AND surface = $2")
            .bind(tg_user_id)
            .bind(surface)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.map(|r| UserSession {
            tg_user_id: r.get("tg_user_id"),
            surface: r.get("surface"),
            round: r.get::<i32, _>("round").max(0) as usize,
            seen_keys: r.get("seen_keys"),
            updated_at: r.get("updated_at"),
        }))
    }

    async fn upsert_user_session(&self, session: &UserSession) -> Result<UserSession> {
        let round = session.round.min(i32::MAX as usize) as i32;
        let row = sqlx::query(
            r#"
            INSERT INTO user_sessions (tg_user_id, surface, round, seen_keys, updated_at)
            VALUES ($1, $2, $3, $4, NOW())
            ON CONFLICT (tg_user_id, surface) DO UPDATE SET
                round = EXCLUDED.round,
                seen_keys = EXCLUDED.seen_keys,
                updated_at = NOW()
            RETURNING *
            "#,
        )
        .bind(session.tg_user_id)
        .bind(&session.surface)
        .bind(round)
        .bind(&session.seen_keys)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(UserSession {
            tg_user_id: row.get("tg_user_id"),
            surface: row.get("surface"),
            round: row.get::<i32, _>("round").max(0) as usize,
            seen_keys: row.get("seen_keys"),
            updated_at: row.get("updated_at"),
        })
    }

    async fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let row = sqlx::query("SELECT value FROM app_settings WHERE key = $1")
            .bind(key)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.map(|r| r.get("value")))
    }

    async fn put_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        sqlx::query(
            "INSERT INTO app_settings (key, value) VALUES ($1, $2) \
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = NOW()",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn append_audit_log(&self, action: &str, target: &str, detail: &serde_json::Value) -> Result<()> {
        sqlx::query("INSERT INTO admin_audit_log (action, target, detail) VALUES ($1, $2, $3)")
            .bind(action)
            .bind(target)
            .bind(detail)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn list_audit_log(&self, limit: usize) -> Result<Vec<AdminAuditEntry>> {
        let rows = sqlx::query("SELECT * FROM admin_audit_log ORDER BY id DESC LIMIT $1")
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| AdminAuditEntry {
                id: r.get("id"),
                action: r.get("action"),
                target: r.get("target"),
                detail: r.get("detail"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    async fn query_analytics(&self, days: u32, top_n: usize) -> Result<QueryAnalytics> {
        let days = days.clamp(1, 90);
        let since = Utc::now() - chrono::Duration::days(days as i64);
        let totals = sqlx::query(
            r#"
            SELECT COUNT(*) AS total,
                   COUNT(DISTINCT tg_user_id) AS users,
                   COALESCE(AVG(latency_ms), 0)::float8 AS avg_latency,
                   COALESCE(AVG((result_count = 0)::int), 0)::float8 AS zero_rate
            FROM search_logs WHERE created_at >= $1
            "#,
        )
        .bind(since)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let daily = sqlx::query(
            r#"
            SELECT to_char(date_trunc('day', created_at AT TIME ZONE 'Asia/Shanghai'), 'YYYY-MM-DD') AS day,
                   COUNT(*) AS queries,
                   COUNT(DISTINCT tg_user_id) AS users,
                   COALESCE(SUM((result_count = 0)::int), 0)::bigint AS zero_result
            FROM search_logs WHERE created_at >= $1
            GROUP BY 1 ORDER BY 1
            "#,
        )
        .bind(since)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?
        .iter()
        .map(|r| DailyQueryStat {
            day: r.get("day"),
            queries: r.get("queries"),
            users: r.get("users"),
            zero_result: r.get("zero_result"),
        })
        .collect();

        let query_stats = |zero_only: bool| {
            let sql = if zero_only {
                "SELECT LOWER(TRIM(query_raw)) AS q, COUNT(*) AS c, COALESCE(AVG(result_count), 0)::float8 AS avg_results \
                 FROM search_logs WHERE created_at >= $1 AND TRIM(query_raw) <> '' AND result_count = 0 \
                 GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT $2"
            } else {
                "SELECT LOWER(TRIM(query_raw)) AS q, COUNT(*) AS c, COALESCE(AVG(result_count), 0)::float8 AS avg_results \
                 FROM search_logs WHERE created_at >= $1 AND TRIM(query_raw) <> '' \
                 GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT $2"
            };
            let pg = self.pg.clone();
            async move {
                sqlx::query(sql)
                    .bind(since)
                    .bind(top_n as i64)
                    .fetch_all(&pg)
                    .await
                    .map_err(db_err)
                    .map(|rows| {
                        rows.iter()
                            .map(|r| QueryStat {
                                query: r.get("q"),
                                count: r.get("c"),
                                avg_results: r.get("avg_results"),
                            })
                            .collect::<Vec<_>>()
                    })
            }
        };
        let top_queries = query_stats(false).await?;
        let zero_result_queries = query_stats(true).await?;

        let by_bot = sqlx::query(
            "SELECT bot_username, COUNT(*) AS c FROM search_logs WHERE created_at >= $1 GROUP BY 1 ORDER BY 2 DESC",
        )
        .bind(since)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?
        .iter()
        .map(|r| (r.get::<String, _>("bot_username"), r.get::<i64, _>("c")))
        .collect();

        Ok(QueryAnalytics {
            days,
            total_queries: totals.get("total"),
            unique_users: totals.get("users"),
            avg_latency_ms: totals.get("avg_latency"),
            zero_result_rate: totals.get("zero_rate"),
            daily,
            top_queries,
            zero_result_queries,
            by_bot,
        })
    }

    /// 返回 `days` 个北京时间自然日（含今天）的日序列：升序、连续、缺失补零。
    /// 只读现算 `search_logs` / `wallet_transactions`，不落快照、不新建表。
    async fn console_daily_stats(&self, days: u32) -> Result<Vec<ConsoleDailyStat>> {
        let days = days.clamp(1, 90) as i64;
        // 窗口起点 = 北京今天 00:00 往前推 (days-1) 天，再转回 timestamptz 作为比较基准。
        let win_start: DateTime<Utc> = sqlx::query_scalar(
            "SELECT (date_trunc('day', NOW() AT TIME ZONE 'Asia/Shanghai') - ($1::int - 1) * INTERVAL '1 day') AT TIME ZONE 'Asia/Shanghai'",
        )
        .bind(days as i32)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        let today: NaiveDate =
            sqlx::query_scalar("SELECT (NOW() AT TIME ZONE 'Asia/Shanghai')::date")
                .fetch_one(&self.pg)
                .await
                .map_err(db_err)?;

        // 1) 搜索按日聚合
        let search_rows = sqlx::query(
            r#"
            SELECT to_char((created_at AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   COUNT(*)::bigint AS searches,
                   COUNT(DISTINCT tg_user_id)::bigint AS search_users,
                   COALESCE(SUM((result_count = 0)::int), 0)::bigint AS zero_results,
                   COALESCE(AVG(latency_ms), 0)::float8 AS avg_latency,
                   COALESCE(percentile_disc(0.95) WITHIN GROUP (ORDER BY latency_ms), 0)::float8 AS p95_latency
            FROM search_logs WHERE created_at >= $1
            GROUP BY 1
            "#,
        )
        .bind(win_start)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;

        // 2) 新用户：全历史首次搜索日期落在窗口内的用户数
        let new_user_rows = sqlx::query(
            r#"
            SELECT to_char((first_at AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   COUNT(*)::bigint AS n
            FROM (SELECT tg_user_id, MIN(created_at) AS first_at
                  FROM search_logs WHERE tg_user_id IS NOT NULL GROUP BY 1) f
            WHERE first_at >= $1
            GROUP BY 1
            "#,
        )
        .bind(win_start)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;

        // 3) 资金按日聚合
        let money_rows = sqlx::query(
            r#"
            SELECT to_char((created_at AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   COALESCE(SUM(CASE WHEN tx_kind = 'ad_spend' THEN -amount_cents ELSE 0 END), 0)::bigint AS ad_spend,
                   COALESCE(SUM(CASE WHEN tx_kind = 'usdt_deposit' THEN amount_cents ELSE 0 END), 0)::bigint AS recharged
            FROM wallet_transactions WHERE created_at >= $1
            GROUP BY 1
            "#,
        )
        .bind(win_start)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;

        // 合并：从 today-(days-1) 到 today 连续预填零值桶（key 与 SQL 的 to_char 输出完全一致），
        // BTreeMap 按 day 字符串升序迭代，天然满足「升序、连续」。
        let mut buckets: std::collections::BTreeMap<String, ConsoleDailyStat> =
            std::collections::BTreeMap::new();
        let mut cursor = today - chrono::Duration::days(days - 1);
        while cursor <= today {
            let key = cursor.format("%Y-%m-%d").to_string();
            buckets.insert(
                key.clone(),
                ConsoleDailyStat {
                    day: key,
                    ..Default::default()
                },
            );
            cursor += chrono::Duration::days(1);
        }

        for r in &search_rows {
            let day: String = r.get("day");
            if let Some(b) = buckets.get_mut(&day) {
                b.searches = r.get("searches");
                b.search_users = r.get("search_users");
                b.zero_results = r.get("zero_results");
                b.avg_latency_ms = r.get("avg_latency");
                b.p95_latency_ms = r.get("p95_latency");
            }
        }

        for r in &new_user_rows {
            let day: String = r.get("day");
            if let Some(b) = buckets.get_mut(&day) {
                b.new_users = r.get("n");
            }
        }

        for r in &money_rows {
            let day: String = r.get("day");
            if let Some(b) = buckets.get_mut(&day) {
                b.ad_spend_cents = r.get("ad_spend");
                b.recharged_cents = r.get("recharged");
            }
        }

        Ok(buckets.into_values().collect())
    }

}
