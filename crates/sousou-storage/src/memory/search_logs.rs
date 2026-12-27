//! 内存后端的搜索日志：`MemSearchLog` / `MemSearchLogExt` 结构 + 5 个 `push_memory_search_log*` 写入函数。
//!
//! §3.3 / §5.3 T1：与「内存存储核心」不是一个概念，单独成文件。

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
