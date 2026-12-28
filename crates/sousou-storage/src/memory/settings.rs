//! `settings` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。
//! 搜索日志的内存表示（`MemSearchLog` / `MemSearchLogExt` / `MemorySearchLogRow`）与写入
//! 也在本文件：与 `pg/settings.rs`（`record_search_log` / `query_analytics`）同构（§3.3）。

use super::*;

#[derive(Clone)]
#[allow(dead_code)] // R-25 扩展列：与 pg 对齐；memory 侧的读路径(统计/导出)暂未消费，先落库（与 pg 一致）
pub(super) struct MemSearchLog {
    pub(super) at: DateTime<Utc>,
    pub(super) tg_user_id: Option<i64>,
    pub(super) bot_username: String,
    pub(super) query: String,
    pub(super) query_norm: String,
    pub(super) search_task_id: Option<i64>,
    pub(super) result_count: usize,
    pub(super) latency_ms: u64,
    // --- R-25 扩展列：与 pg_redis 的 search_logs 表对齐 ---
    // 之前 record_search_log_ext 把这 7 个字段全部 `_` 前缀丢掉（memory 后端静默丢列）。
    pub(super) source_group_id: Option<i64>,
    pub(super) category: String,
    pub(super) chat_type: String,
    pub(super) branch: String,
    pub(super) bot_profile: String,
    pub(super) section: String,
    pub(super) result_source: String,
}

/// R-25 扩展列（只有 `record_search_log_ext` 才携带的 7 个字段）。
///
/// 单独抽成结构体是为了让「普通 `record_search_log` 路径」用 `Default::default()`
/// 一次性填好空值，而不必在两处构造点重复 7 行 `None` / `String::new()`。
#[derive(Clone, Default)]
#[allow(dead_code)]
pub(super) struct MemSearchLogExt {
    pub(super) source_group_id: Option<i64>,
    pub(super) category: String,
    pub(super) chat_type: String,
    pub(super) branch: String,
    pub(super) bot_profile: String,
    pub(super) section: String,
    pub(super) result_source: String,
}

/// 写入一条内存搜索日志所需的全部字段（§5.3 T4：4 个 `push_memory_search_log*` 共用）。
pub(super) struct MemorySearchLogRow<'a> {
    pub(super) tg_user_id: Option<i64>,
    pub(super) bot_username: &'a str,
    pub(super) query: &'a str,
    pub(super) result_count: usize,
    pub(super) latency_ms: u64,
    pub(super) search_task_id: Option<i64>,
    pub(super) at: DateTime<Utc>,
    pub(super) ext: MemSearchLogExt,
}

const MEM_SEARCH_LOG_CAP: usize = 50_000;

impl MemoryStorage {
    /// 测试/回放支持：写入一条指定时间的搜索日志，不改变生产检索日志的时间来源。
    #[doc(hidden)]
    pub fn record_search_log_at(
        &self,
        tg_user_id: Option<i64>,
        bot_username: &str,
        query: &str,
        result_count: usize,
        latency_ms: u64,
        at: DateTime<Utc>,
    ) {
        self.push_memory_search_log_with_ext(MemorySearchLogRow {
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            search_task_id: None,
            at,
            ext: MemSearchLogExt::default(),
        });
    }

    pub(super) fn push_memory_search_log(&self, row: MemorySearchLogRow<'_>) {
        // 普通路径没有 R-25 扩展列，全部落空值（与 pg_redis 的 `record_search_log` 一致）。
        self.push_memory_search_log_with_ext(row);
    }

    /// R-25：带扩展列的写入（`record_search_log_ext` 走这里，不再丢列）。
    pub(super) fn push_memory_search_log_ext(&self, row: MemorySearchLogRow<'_>) {
        self.push_memory_search_log_with_ext(row);
    }

    fn push_memory_search_log_with_ext(&self, row: MemorySearchLogRow<'_>) {
        let MemorySearchLogRow {
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            search_task_id,
            at,
            ext,
        } = row;
        let mut logs = self.search_logs.write();
        if let Some(task_id) = search_task_id {
            if logs.iter().any(|log| log.search_task_id == Some(task_id)) {
                return;
            }
        }
        // 按北京自然日计数：跨天自动归零，与 PG 侧 `(NOW() AT TIME ZONE 'Asia/Shanghai')` 口径一致。
        let today = beijing_day(Utc::now());
        {
            let mut q = self.queries_today.lock();
            if q.0 != today {
                *q = (today, 0);
            }
            q.1 += 1;
        }
        if logs.len() >= MEM_SEARCH_LOG_CAP {
            logs.drain(..MEM_SEARCH_LOG_CAP / 10);
        }
        logs.push(MemSearchLog {
            at,
            tg_user_id,
            bot_username: bot_username.to_string(),
            query: query.to_string(),
            query_norm: normalize_keyword(query),
            search_task_id,
            result_count,
            latency_ms,
            source_group_id: ext.source_group_id,
            category: ext.category,
            chat_type: ext.chat_type,
            branch: ext.branch,
            bot_profile: ext.bot_profile,
            section: ext.section,
            result_source: ext.result_source,
        });
        drop(logs);
        if let Some(uid) = tg_user_id {
            let trimmed = query.trim();
            if !trimmed.is_empty() {
                let mut list = self.user_queries.entry(uid).or_default();
                list.retain(|q| q != trimmed);
                list.insert(0, trimmed.to_string());
                list.truncate(10);
            }
        }
    }
}

#[async_trait]
impl SettingsStore for MemoryStorage {
    async fn record_search_log(
        &self,
        tg_user_id: Option<i64>,
        _source_group_id: Option<i64>,
        bot_username: &str,
        query: &str,
        _category: &str,
        result_count: usize,
        latency_ms: u64,
        _chat_type: &str,
    ) -> Result<()> {
        self.push_memory_search_log(MemorySearchLogRow {
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            search_task_id: None,
            at: Utc::now(),
            ext: MemSearchLogExt::default(),
        });
        Ok(())
    }

    async fn get_user_recent_queries(&self, tg_user_id: i64, limit: usize) -> Result<Vec<String>> {
        Ok(self
            .user_queries
            .get(&tg_user_id)
            .map(|v| v.iter().take(limit).cloned().collect())
            .unwrap_or_default())
    }

    async fn list_user_traffic_events(
        &self,
        tg_user_id: i64,
        since: Option<DateTime<Utc>>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>> {
        let mut rows: Vec<TrafficEvent> = self
            .traffic_events
            .read()
            .iter()
            .filter(|e| e.tg_user_id == Some(tg_user_id))
            .filter(|e| since.is_none_or(|s| e.occurred_at.or(e.received_at).is_some_and(|t| t >= s)))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.clamp(1, 5000));
        Ok(rows)
    }

    async fn get_documents_batch(&self, doc_ids: &[String]) -> Result<HashMap<String, IndexedDocument>> {
        let mut out = HashMap::new();
        for id in doc_ids {
            if let Some(doc) = self.docs.get(id) {
                out.insert(id.clone(), doc.clone());
            }
        }
        Ok(out)
    }

    async fn get_user_preference(&self, tg_user_id: i64) -> Result<Option<UserPreference>> {
        Ok(self.user_preferences.get(&tg_user_id).map(|p| p.clone()))
    }

    async fn upsert_user_preference(&self, pref: &UserPreference) -> Result<UserPreference> {
        let mut row = normalize_user_preference(pref.clone());
        row.updated_at = Some(Utc::now());
        self.user_preferences.insert(row.tg_user_id, row.clone());
        Ok(row)
    }

    async fn clear_user_preference(&self, tg_user_id: i64) -> Result<()> {
        self.user_preferences.remove(&tg_user_id);
        Ok(())
    }

    async fn get_user_session(&self, tg_user_id: i64, surface: &str) -> Result<Option<UserSession>> {
        Ok(self
            .user_sessions
            .read()
            .get(&(tg_user_id, surface.to_string()))
            .cloned())
    }

    async fn upsert_user_session(&self, session: &UserSession) -> Result<UserSession> {
        let mut row = session.clone();
        row.updated_at = Some(Utc::now());
        self.user_sessions
            .write()
            .insert((row.tg_user_id, row.surface.clone()), row.clone());
        Ok(row)
    }

    async fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        Ok(self.settings.get(key).map(|v| v.clone()))
    }

    async fn put_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        self.settings.insert(key.to_string(), value.clone());
        Ok(())
    }

    async fn append_audit_log(&self, action: &str, target: &str, detail: &serde_json::Value) -> Result<()> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.audit.write().push(AdminAuditEntry {
            id,
            action: action.to_string(),
            target: target.to_string(),
            detail: detail.clone(),
            created_at: Utc::now(),
        });
        Ok(())
    }

    async fn list_audit_log(&self, limit: usize) -> Result<Vec<AdminAuditEntry>> {
        Ok(self.audit.read().iter().rev().take(limit).cloned().collect())
    }

    async fn query_analytics(&self, days: u32, top_n: usize) -> Result<QueryAnalytics> {
        let days = days.clamp(1, 90);
        let since = Utc::now() - Duration::days(days as i64);
        let logs: Vec<MemSearchLog> = self.search_logs.read().iter().filter(|l| l.at >= since).cloned().collect();
        let total = logs.len() as i64;
        let users: HashSet<i64> = logs.iter().filter_map(|l| l.tg_user_id).collect();
        let zero = logs.iter().filter(|l| l.result_count == 0).count() as i64;

        let mut daily: std::collections::BTreeMap<String, (i64, HashSet<i64>, i64)> = Default::default();
        let mut per_query: HashMap<String, (i64, i64)> = HashMap::new();
        let mut per_zero: HashMap<String, i64> = HashMap::new();
        let mut per_bot: HashMap<String, i64> = HashMap::new();
        for l in &logs {
            // 日桶按北京时间（UTC+8）切，与全站口径一致（`since` 仍是滚动窗口）。
            let d = daily
                .entry(beijing_day(l.at).format("%Y-%m-%d").to_string())
                .or_default();
            d.0 += 1;
            if let Some(u) = l.tg_user_id {
                d.1.insert(u);
            }
            let q = l.query.trim().to_lowercase();
            if !q.is_empty() {
                let e = per_query.entry(q.clone()).or_default();
                e.0 += 1;
                e.1 += l.result_count as i64;
                if l.result_count == 0 {
                    d.2 += 1;
                    *per_zero.entry(q).or_default() += 1;
                }
            } else if l.result_count == 0 {
                d.2 += 1;
            }
            *per_bot.entry(l.bot_username.clone()).or_default() += 1;
        }
        let rank = |m: Vec<QueryStat>| {
            let mut m = m;
            m.sort_by(|a, b| b.count.cmp(&a.count).then(a.query.cmp(&b.query)));
            m.truncate(top_n);
            m
        };
        let top_queries = rank(
            per_query
                .iter()
                .map(|(q, (c, r))| QueryStat { query: q.clone(), count: *c, avg_results: *r as f64 / *c as f64 })
                .collect(),
        );
        let zero_result_queries = rank(
            per_zero
                .into_iter()
                .map(|(q, c)| QueryStat { query: q, count: c, avg_results: 0.0 })
                .collect(),
        );
        let mut by_bot: Vec<(String, i64)> = per_bot.into_iter().collect();
        by_bot.sort_by(|a, b| b.1.cmp(&a.1));

        Ok(QueryAnalytics {
            days,
            total_queries: total,
            unique_users: users.len() as i64,
            avg_latency_ms: if total > 0 { logs.iter().map(|l| l.latency_ms as f64).sum::<f64>() / total as f64 } else { 0.0 },
            zero_result_rate: if total > 0 { zero as f64 / total as f64 } else { 0.0 },
            daily: daily
                .into_iter()
                .map(|(day, (q, u, z))| DailyQueryStat { day, queries: q, users: u.len() as i64, zero_result: z })
                .collect(),
            top_queries,
            zero_result_queries,
            by_bot,
        })
    }

    async fn console_daily_stats(&self, days: u32) -> Result<Vec<ConsoleDailyStat>> {
        let days = days.clamp(1, 90);
        let today = Self::today();
        let first_day = today - Duration::days(days as i64 - 1);
        let (window_start, _) = sousou_core::earning::beijing_day_bounds(first_day);
        // 按 day 字符串 (YYYY-MM-DD) 聚合；BTreeMap 保证输出按日升序、且长度恰为 days。
        use std::collections::BTreeMap;
        let mut buckets: BTreeMap<String, ConsoleDailyStat> = BTreeMap::new();
        for i in 0..days {
            let day = (first_day + Duration::days(i as i64)).format("%Y-%m-%d").to_string();
            buckets.insert(day.clone(), ConsoleDailyStat { day, ..Default::default() });
        }
        // 1) 搜索日志：searches / search_users / zero_results / avg_latency
        //    一天内去重用户用临时 HashSet<i64>（不进 ConsoleDailyStat）。
        let logs = self.search_logs.read();
        let mut day_users: HashMap<String, HashSet<i64>> = HashMap::new();
        let mut lat_sum: HashMap<String, (u64, u64)> = HashMap::new(); // (sum_ms, count)
        // 当天耗时的原始样本，用于算 P95（口径同 dashboard.js 的 ttsP95）。
        let mut lat_samples: HashMap<String, Vec<u64>> = HashMap::new();
        let mut first_seen: HashMap<i64, DateTime<Utc>> = HashMap::new();
        for l in logs.iter() {
            // 全历史首次搜索时间：用于 new_users（不受 window 过滤影响）。
            if let Some(uid) = l.tg_user_id {
                first_seen
                    .entry(uid)
                    .and_modify(|t| {
                        if l.at < *t {
                            *t = l.at;
                        }
                    })
                    .or_insert(l.at);
            }
            if l.at < window_start {
                continue;
            }
            let key = beijing_day(l.at).format("%Y-%m-%d").to_string();
            let Some(b) = buckets.get_mut(&key) else { continue };
            b.searches += 1;
            if l.result_count == 0 {
                b.zero_results += 1;
            }
            if let Some(uid) = l.tg_user_id {
                day_users.entry(key.clone()).or_default().insert(uid);
            }
            let e = lat_sum.entry(key.clone()).or_insert((0, 0));
            e.0 += l.latency_ms;
            e.1 += 1;
            lat_samples.entry(key).or_default().push(l.latency_ms);
        }
        drop(logs);
        for (key, b) in buckets.iter_mut() {
            if let Some(us) = day_users.get(key) {
                b.search_users = us.len() as i64;
            }
            if let Some((sum, n)) = lat_sum.get(key) {
                b.avg_latency_ms = if *n > 0 { *sum as f64 / *n as f64 } else { 0.0 };
            }
            // P95：当天 latency 升序排列后取 ceil(n*0.95)-1 号元素（同 dashboard.js ttsP95）。
            if let Some(samples) = lat_samples.get_mut(key) {
                samples.sort_unstable();
                let n = samples.len();
                let idx = if n == 0 { 0 } else { ((n as f64) * 0.95).ceil() as usize - 1 };
                let idx = idx.min(n.saturating_sub(1));
                b.p95_latency_ms = if n > 0 { samples[idx] as f64 } else { 0.0 };
            }
        }
        // 2) new_users：全历史首次搜索日期落在窗口内的用户，按首次搜索日归属。
        for (_uid, t) in first_seen.iter() {
            if *t < window_start {
                continue;
            }
            let key = beijing_day(*t).format("%Y-%m-%d").to_string();
            if let Some(b) = buckets.get_mut(&key) {
                b.new_users += 1;
            }
        }
        // 3) 资金流水：ad_spend / usdt_deposit。
        for t in self.ledger.read().iter() {
            if t.created_at < window_start {
                continue;
            }
            let key = beijing_day(t.created_at).format("%Y-%m-%d").to_string();
            let Some(b) = buckets.get_mut(&key) else { continue };
            if t.tx_kind == "ad_spend" {
                b.ad_spend_cents += -t.amount_cents;
            } else if t.tx_kind == "usdt_deposit" {
                b.recharged_cents += t.amount_cents;
            }
        }
        Ok(buckets.into_values().collect())
    }

}
