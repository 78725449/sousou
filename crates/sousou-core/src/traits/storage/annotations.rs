//! `annotations` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + AnnotationsStore + ...`。

use super::super::*;
use async_trait::async_trait;

/// `record_search_log_ext` 的一行搜索日志（R-25 扩展列版，§5.3 T4 收参）。
pub struct SearchLogRecordExt<'a> {
    pub tg_user_id: Option<i64>,
    pub source_group_id: Option<i64>,
    pub bot_username: &'a str,
    pub query: &'a str,
    pub category: &'a str,
    pub result_count: usize,
    pub latency_ms: u64,
    pub chat_type: &'a str,
    pub branch: &'a str,
    pub bot_profile: &'a str,
    pub section: &'a str,
    pub result_source: &'a str,
    pub search_task_id: Option<i64>,
}

#[async_trait]
pub trait AnnotationsStore: Send + Sync {
    // --- 统一标注层（Annotation Layer，P0-0） ---
    /// 写入标注：同 (subject_type, subject_id, key) 的旧 active 置 superseded 后插入新 active；返回新写入条数。
    async fn upsert_annotations(&self, annotations: &[crate::annotation::Annotation]) -> Result<usize>;
    /// 列出某主体当前 active 标注（按 key 升序）。
    async fn list_annotations(&self, subject_type: &str, subject_id: &str) -> Result<Vec<crate::annotation::Annotation>>;
    /// 版本重打后：把某来源（默认规则）不再产出的旧 active 标注置 retired（保留历史）。
    ///
    /// 无默认实现：历史上这里曾是 `Ok(0)` 空操作，导致某个后端「看起来实现了」但
    /// 标注永不 retire。现在要求每个实现显式写出（memory 与 pg_redis 均已实现）。
    async fn retire_annotations_except(
        &self,
        subject_type: &str,
        subject_id: &str,
        source: crate::annotation::AnnotationSource,
        keep_keys: &[String],
    ) -> Result<usize>;
    /// 批量列出多个主体的 active 标注（列表 / 徽章投影用；返回非空主体）。
    async fn list_annotations_for_subjects(
        &self,
        subject_type: &str,
        subject_ids: &[String],
    ) -> Result<HashMap<String, Vec<crate::annotation::Annotation>>> {
        let mut out = HashMap::new();
        for id in subject_ids {
            let anns = self.list_annotations(subject_type, id).await?;
            if !anns.is_empty() {
                out.insert(id.clone(), anns);
            }
        }
        Ok(out)
    }
    /// 单个关键词在 `[from, to)` 内的实际搜索次数（关键词排名查价/广告曝光口径）。
    async fn keyword_search_count(
        &self,
        keyword: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<i64>;
    /// 热搜词统计：search_logs 中 `[from, to)` 内的非空 query_raw 按次数排行。
    async fn hot_keywords(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<(String, i64)>>;
    /// RI-06 需求侧趋势：按时间窗聚合非空查询的搜索次数与零结果次数（不替代 hot_keywords）。
    async fn search_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<SearchTermCount>>;
    /// RI-06 供给侧趋势：按时间窗统计可索引非卡片文档的真实分母与词族命中。
    async fn content_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        groups: &[ContentTermGroupQuery],
    ) -> Result<ContentTermCounts>;
    /// R-25: search log with branch / section / result source / bot profile.
    ///
    /// 无默认实现：历史上这里有一个「只转发 8 参数版」的默认实现，会**静默丢弃**
    /// branch / bot_profile / section / result_source / search_task_id 五个列
    /// （会重演 `retire_annotations_except` 的 `Ok(0)` 教训）。现在要求每个存储后端
    /// 显式实现（memory 与 pg_redis 均已实现）。
    ///
    /// §5.3 T4：13 个参数收成 [`SearchLogRecordExt`]。
    async fn record_search_log_ext(&self, record: &SearchLogRecordExt<'_>) -> Result<()>;
    /// Short-lived token -> query text map backing bot pagination buttons and deep links
    /// (callback_data and start parameters are capped at 64 bytes).
    async fn put_query_token(&self, token: &str, query: &str) -> Result<()>;
    async fn get_query_token(&self, token: &str) -> Result<Option<String>>;
    /// 删除一个短时令牌（`get_query_token` 的反向操作）。
    ///
    /// 无默认实现：交互令牌的「一次性消费」语义完全依赖它，后端漏实现会静默退化为
    /// 「24h 内可无限重放」，因此要求每个存储后端显式声明自己的删除能力。
    async fn delete_query_token(&self, token: &str) -> Result<()>;
    /// Short-lived interaction token payload (MenuDoc actions/region continuation).
    /// Reuses the same shared token storage as search pagination; payload carries
    /// its own expiry and user/chat binding.
    async fn put_interaction_token(&self, token: &str, payload: &str) -> Result<()> {
        self.put_query_token(&format!("mi:{token}"), payload).await
    }
    async fn get_interaction_token(&self, token: &str) -> Result<Option<String>> {
        self.get_query_token(&format!("mi:{token}")).await
    }
    /// 读取并**消费**交互令牌（一次性）：命中即删除，避免同一按钮在 TTL 内被重放。
    ///
    /// 默认实现先取后删；`get` 为空时不写操作，避免无谓的删除往返。
    async fn take_interaction_token(&self, token: &str) -> Result<Option<String>> {
        let key = format!("mi:{token}");
        let value = self.get_query_token(&key).await?;
        if value.is_some() {
            self.delete_query_token(&key).await?;
        }
        Ok(value)
    }
    async fn get_metrics(&self) -> Result<SystemMetrics>;
}
