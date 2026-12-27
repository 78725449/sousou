//! `moderation` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + ModerationStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait ModerationStore: Send + Sync {
    // --- Moderation: reports, takedown, peers ---
    async fn create_report(&self, reporter_uid: Option<i64>, target: &str, reason: &str) -> Result<i64>;
    /// 统一风险事件入口：`event_type` 为 report（用户举报）或 risk_warning（风险预警）。
    async fn create_moderation_event(
        &self,
        event_type: &str,
        reporter_uid: Option<i64>,
        target: &str,
        reason: &str,
        snapshot: serde_json::Value,
    ) -> Result<i64>;
    async fn list_reports(&self, status: Option<&str>, limit: usize) -> Result<Vec<ContentReport>>;
    async fn get_report(&self, id: i64) -> Result<Option<ContentReport>>;
    async fn resolve_report(&self, id: i64, status: &str, resolution: &str) -> Result<Option<ContentReport>>;
    async fn remove_blacklist_rule(&self, id: i64) -> Result<bool>;
    async fn set_peer_status(&self, peer_id: i64, status: &str) -> Result<bool>;
    /// 内容可见性开关（indexed / hidden）。
    async fn set_document_status(&self, doc_id: &str, status: &str) -> Result<bool>;
    /// 某主体下所有内容的可见性（随主体索引开关联动）。
    /// 候选文档中处于隐藏状态的 doc_id 集合（搜索时过滤用）。
    async fn hidden_document_ids(&self, doc_ids: &[String]) -> Result<std::collections::HashSet<String>>;
    /// 读取用户展示资料缓存（昵称 / @username）。
    async fn get_user_profiles(&self, tg_user_ids: &[i64]) -> Result<HashMap<i64, TgUserProfile>>;
    /// 写入/更新用户展示资料缓存（Bot 消息、回调、MiniApp 验签时顺手调用）。
    async fn upsert_user_profile(&self, profile: &TgUserProfile) -> Result<()>;
    /// 生命周期档位流转（G/F/E/D）：认领或审核通过 F/G→E，到期 E→D 等。
    async fn set_peer_tier(
        &self,
        peer_id: i64,
        tier: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<bool>;
    /// 新秀扶持期满：所有 E 档且 `tier_since <= cutoff` 的同学自动毕业为 D，返回数量。
    async fn graduate_expired_newcomers(&self, cutoff: DateTime<Utc>) -> Result<usize>;
    async fn set_peer_nsfw(&self, peer_id: i64, is_nsfw: bool) -> Result<bool>;
    /// Manual category override from the console (`None` clears it).
    async fn set_peer_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool>;
    /// Manual resource-type override (`channel` / `group`).
    async fn set_peer_type(&self, peer_id: i64, peer_type: &str) -> Result<bool>;
    /// 收录分类 = 内容分类（hot_categories.id）。
    async fn set_peer_hot_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool>;
    async fn find_peer_by_username(&self, username: &str) -> Result<Option<TgPeer>>;
    /// Per-peer post statistics (cards excluded) for the content-quality score.
    async fn peer_content_stats(&self) -> Result<HashMap<i64, ContentStats>>;
    /// RI-05：按主体汇总 DB 可索引覆盖（status=indexed / hidden）供词法索引对账；只读事实查询。
    /// `peer_ids=None` 表示全部主体，`Some(&[])` 返回空。
    async fn peer_document_stats(
        &self,
        peer_ids: Option<&[i64]>,
    ) -> Result<HashMap<i64, PeerDocumentStats>>;
    /// Earliest `indexed_at` per peer (first time indexed), used by the newcomer ranking.
    async fn peer_first_indexed(&self, peer_ids: &[i64]) -> Result<HashMap<i64, DateTime<Utc>>>;
    /// Stores recomputed content-quality scores; leaves `updated_at` alone (derived data).
    async fn update_peer_quality(&self, updates: &[(i64, f64)]) -> Result<()>;
    /// Posts (not channel/group cards) carrying exactly this text fingerprint, any peer.
    async fn list_documents_by_simhash(&self, simhash: u64) -> Result<Vec<IndexedDocument>>;
    /// Fingerprints of posts found in at least `min_peers` distinct peers (cross-posted text).
    async fn cross_posted_simhashes(&self, min_peers: usize) -> Result<Vec<u64>>;
    /// Peers with exactly this title (at most 20), for spotting one chat under several usernames.
    async fn find_peers_by_title(&self, title: &str) -> Result<Vec<TgPeer>>;
    async fn record_peer_review(&self, review: &PeerReview) -> Result<()>;
    async fn get_peer_review(&self, peer_id: i64) -> Result<Option<PeerReview>>;
    async fn list_peer_document_ids(&self, peer_id: i64) -> Result<Vec<String>>;
    async fn delete_documents(&self, doc_ids: &[String]) -> Result<usize>;
    async fn search_peers_admin(
        &self,
        query: Option<&str>,
        status: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<PeerAdminView>>;
}
