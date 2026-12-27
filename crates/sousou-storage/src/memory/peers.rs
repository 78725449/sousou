//! `peers` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl PeersStore for MemoryStorage {
    async fn upsert_peer(&self, peer: &TgPeer) -> Result<()> {
        let mut next = peer.clone();
        if let Some(existing) = self.peers.get(&peer.id) {
            // Like the SQL upsert: moderation state and crawl progress survive a recrawl.
            next.status = existing.status.clone();
            next.tgcred_score = existing.tgcred_score;
            next.quality_score = existing.quality_score;
            next.impersonation_risk = existing.impersonation_risk;
            next.last_crawled_msg_id = next.last_crawled_msg_id.max(existing.last_crawled_msg_id);
        }
        // 与 PG `ON CONFLICT (id) DO UPDATE SET tier = EXCLUDED.tier` 对齐：tier 无条件覆盖。
        // 评级粘滞由调用方（engine::ingest_peer）在写入前从既有记录复制，不在本函数里做继承。
        self.peers.insert(peer.id, next);
        Ok(())
    }

    async fn get_peer(&self, peer_id: i64) -> Result<Option<TgPeer>> {
        Ok(self.peers.get(&peer_id).map(|v| v.clone()))
    }

    async fn get_peers_batch(&self, peer_ids: &[i64]) -> Result<HashMap<i64, TgPeer>> {
        let mut out = HashMap::with_capacity(peer_ids.len());
        for id in peer_ids {
            if let Some(p) = self.peers.get(id) {
                out.insert(*id, p.clone());
            }
        }
        Ok(out)
    }

    async fn peer_hot_categories(&self, peer_ids: &[i64]) -> Result<HashMap<i64, Option<i64>>> {
        let mut out = HashMap::with_capacity(peer_ids.len());
        for id in peer_ids {
            if let Some(v) = self.peer_hot_categories.get(id) {
                out.insert(*id, *v);
            }
        }
        Ok(out)
    }

    async fn list_all_peers(&self) -> Result<Vec<TgPeer>> {
        Ok(self
            .peers
            .iter()
            .filter(|e| e.status == PEER_STATUS_INDEXED)
            .map(|e| e.value().clone())
            .collect())
    }

    async fn update_peer_scores(&self, updates: &[(i64, f64, bool)]) -> Result<()> {
        for (peer_id, cred, scam_risk) in updates {
            if let Some(mut p) = self.peers.get_mut(peer_id) {
                p.tgcred_score = *cred;
                p.impersonation_risk = *scam_risk;
                p.updated_at = Utc::now();
            }
        }
        Ok(())
    }

    async fn record_graph_edge(&self, edge: &GraphEdge) -> Result<()> {
        let mut g = self.edges.write();
        let entry = g
            .entry((edge.src_peer_id, edge.dst_peer_id, edge.edge_kind))
            .or_insert(0.0);
        *entry = (*entry + edge.weight).min(10.0);
        Ok(())
    }

    async fn list_graph_edges(&self) -> Result<Vec<GraphEdge>> {
        let g = self.edges.read();
        Ok(g.iter()
            .map(|((src, dst, kind), w)| GraphEdge {
                src_peer_id: *src,
                dst_peer_id: *dst,
                edge_kind: *kind,
                weight: *w,
            })
            .collect())
    }

}
