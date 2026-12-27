//! `peers` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl PeersStore for PostgresRedisStorage {
    async fn upsert_peer(&self, peer: &TgPeer) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO tg_peers (
                id, username, invite_hash, peer_type, title, about, member_count, online_count,
                avg_views, active_posters_ratio, tgcred_score, impersonation_risk, is_nsfw,
                simhash, status, tier, tier_since, resident_account_id, last_crawled_msg_id, last_message_at, updated_at
            ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,NOW())
            ON CONFLICT (id) DO UPDATE SET
                username = COALESCE(EXCLUDED.username, tg_peers.username),
                peer_type = EXCLUDED.peer_type,
                last_crawled_at = NOW(),
                invite_hash = COALESCE(EXCLUDED.invite_hash, tg_peers.invite_hash),
                title = EXCLUDED.title,
                about = EXCLUDED.about,
                member_count = EXCLUDED.member_count,
                online_count = EXCLUDED.online_count,
                avg_views = EXCLUDED.avg_views,
                active_posters_ratio = EXCLUDED.active_posters_ratio,
                is_nsfw = EXCLUDED.is_nsfw,
                simhash = EXCLUDED.simhash,
                tier = EXCLUDED.tier,
                tier_since = EXCLUDED.tier_since,
                resident_account_id = EXCLUDED.resident_account_id,
                last_crawled_msg_id = GREATEST(tg_peers.last_crawled_msg_id, EXCLUDED.last_crawled_msg_id),
                last_message_at = COALESCE(EXCLUDED.last_message_at, tg_peers.last_message_at),
                updated_at = NOW()
            "#,
        )
        .bind(peer.id)
        .bind(&peer.username)
        .bind(&peer.invite_hash)
        .bind(&peer.peer_type)
        .bind(&peer.title)
        .bind(&peer.about)
        .bind(peer.member_count)
        .bind(peer.online_count)
        .bind(peer.avg_views)
        .bind(peer.active_posters_ratio)
        .bind(peer.tgcred_score)
        .bind(peer.impersonation_risk)
        .bind(peer.is_nsfw)
        .bind(peer.simhash as i64)
        .bind(&peer.status)
        .bind(&peer.tier)
        .bind(peer.tier_since)
        .bind(&peer.resident_account_id)
        .bind(peer.last_crawled_msg_id)
        .bind(peer.last_message_at)
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(())
    }

    async fn get_peer(&self, peer_id: i64) -> Result<Option<TgPeer>> {
        let row = sqlx::query("SELECT * FROM tg_peers WHERE id = $1")
            .bind(peer_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.as_ref().map(Self::row_to_peer))
    }

    async fn get_peers_batch(&self, peer_ids: &[i64]) -> Result<HashMap<i64, TgPeer>> {
        if peer_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query("SELECT * FROM tg_peers WHERE id = ANY($1)")
            .bind(peer_ids)
            .fetch_all(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| {
                let p = Self::row_to_peer(r);
                (p.id, p)
            })
            .collect())
    }

    async fn peer_hot_categories(&self, peer_ids: &[i64]) -> Result<HashMap<i64, Option<i64>>> {
        if peer_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query("SELECT id, hot_category_id FROM tg_peers WHERE id = ANY($1)")
            .bind(peer_ids)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        let mut out = HashMap::with_capacity(rows.len());
        for r in rows {
            let id: i64 = r.get("id");
            let category: Option<i64> = r.try_get("hot_category_id").unwrap_or(None);
            out.insert(id, category);
        }
        Ok(out)
    }

    async fn list_all_peers(&self) -> Result<Vec<TgPeer>> {
        let rows = sqlx::query("SELECT * FROM tg_peers WHERE status = 'indexed'")
            .fetch_all(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows.iter().map(Self::row_to_peer).collect())
    }

    async fn update_peer_scores(&self, updates: &[(i64, f64, bool)]) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        // One statement for the whole graph; scores are derived data, so `updated_at`
        // (shown as the channel's last update) is left alone.
        let ids: Vec<i64> = updates.iter().map(|u| u.0).collect();
        let creds: Vec<f64> = updates.iter().map(|u| u.1).collect();
        let risks: Vec<bool> = updates.iter().map(|u| u.2).collect();
        sqlx::query(
            r#"
            UPDATE tg_peers p SET tgcred_score = u.cred, impersonation_risk = u.risk
            FROM UNNEST($1::bigint[], $2::float8[], $3::bool[]) AS u(id, cred, risk)
            WHERE p.id = u.id
            "#,
        )
        .bind(&ids)
        .bind(&creds)
        .bind(&risks)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn record_graph_edge(&self, edge: &GraphEdge) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO peer_graph_edges (src_peer_id, dst_peer_id, edge_kind, weight, updated_at)
            VALUES ($1, $2, $3, $4, NOW())
            ON CONFLICT (src_peer_id, dst_peer_id, edge_kind)
            DO UPDATE SET weight = LEAST(peer_graph_edges.weight + EXCLUDED.weight, 10.0), updated_at = NOW()
            "#,
        )
        .bind(edge.src_peer_id)
        .bind(edge.dst_peer_id)
        .bind(edge.edge_kind.as_str())
        .bind(edge.weight)
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(())
    }

    async fn list_graph_edges(&self) -> Result<Vec<GraphEdge>> {
        let rows = sqlx::query("SELECT src_peer_id, dst_peer_id, edge_kind, weight FROM peer_graph_edges")
            .fetch_all(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| {
                let k: String = r.get("edge_kind");
                let edge_kind = match k.as_str() {
                    "forward" => EdgeKind::Forward,
                    "recommendation" => EdgeKind::Recommendation,
                    "mention" => EdgeKind::Mention,
                    _ => EdgeKind::Link,
                };
                GraphEdge {
                    src_peer_id: r.get("src_peer_id"),
                    dst_peer_id: r.get("dst_peer_id"),
                    edge_kind,
                    weight: r.get("weight"),
                }
            })
            .collect())
    }

}
