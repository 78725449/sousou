//! `admission` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + AdmissionStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait AdmissionStore: Send + Sync {
    // --- 收录审核（admission_reviews）：唯一审核事实源 ---
    /// 按 `chat_id` 唯一写入；重复提交会刷新申请内容。
    async fn upsert_admission_review(&self, review: &AdmissionReview) -> Result<AdmissionReview>;
    async fn get_admission_review(&self, id: i64) -> Result<Option<AdmissionReview>>;
    async fn get_admission_review_by_chat(&self, chat_id: i64) -> Result<Option<AdmissionReview>>;
    async fn list_admission_reviews(
        &self,
        status: Option<&str>,
        kind: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AdmissionReview>>;
    async fn review_admission(
        &self,
        id: i64,
        flow_status: &str,
        tier: &str,
        note: &str,
        reviewed_by: i64,
        human_result: Option<&serde_json::Value>,
    ) -> Result<Option<AdmissionReview>>;
    /// 榜单/搜索/后台用的采集窗口指标（非观察期）。
    async fn peer_window_stats(&self, peer_ids: &[i64], days: i32) -> Result<HashMap<i64, PeerWindowStats>>;
    /// Per-day metrics for the last `days` days (oldest first).
    async fn peer_daily_stats(
        &self,
        peer_ids: &[i64],
        days: i32,
    ) -> Result<HashMap<i64, Vec<PeerDayStats>>>;
    /// 管理后台「收录列表」用：按 doc_kind 取已入库内容，`kinds` 为空表示全部。
    async fn list_documents_admin(
        &self,
        kinds: &[DocKind],
        limit: usize,
        offset: usize,
    ) -> Result<Vec<IndexedDocument>>;
}
