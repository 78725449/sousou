//! `peers` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + PeersStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait PeersStore: Send + Sync {
    // --- Peers & Graph ---
    async fn upsert_peer(&self, peer: &TgPeer) -> Result<()>;
    async fn get_peer(&self, peer_id: i64) -> Result<Option<TgPeer>>;
    async fn get_peers_batch(&self, peer_ids: &[i64]) -> Result<HashMap<i64, TgPeer>>;
    /// 频道/群组的收录分类（tg_peers.hot_category_id），批量读取。
    async fn peer_hot_categories(&self, peer_ids: &[i64]) -> Result<HashMap<i64, Option<i64>>>;
    /// Every live peer: `active` ones and those `pending` a human review (retired and
    /// taken-down peers are left out).
    async fn list_all_peers(&self) -> Result<Vec<TgPeer>>;
    async fn update_peer_scores(
        &self,
        updates: &[(i64, f64, bool)], // (peer_id, tgcred_score, impersonation_risk)
    ) -> Result<()>;
    async fn record_graph_edge(&self, edge: &GraphEdge) -> Result<()>;
    async fn list_graph_edges(&self) -> Result<Vec<GraphEdge>>;
}
