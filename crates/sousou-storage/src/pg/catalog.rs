//! `catalog` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl CatalogStore for PostgresRedisStorage {
    async fn upsert_document(&self, doc: &IndexedDocument) -> Result<()> {
        let meta = serde_json::to_value(&doc.media_meta).unwrap_or_default();
        let peer_ref = if doc.peer_id == 0 { None } else { Some(doc.peer_id) };
        sqlx::query(
            r#"
            INSERT INTO indexed_documents (
                doc_id, doc_kind, peer_id, peer_username, peer_title, message_id, url, title, body,
                media_codes, media_meta, media_fingerprint, is_nsfw, has_vector, tier, views, forwards,
                replies, reactions, impressions, clicks, simhash, status, gate_reason, published_at, entity_keys, profile_version,
                indexed_at
            ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26,$27,NOW())
            ON CONFLICT (doc_id) DO UPDATE SET
                title = EXCLUDED.title,
                body = EXCLUDED.body,
                media_codes = EXCLUDED.media_codes,
                media_meta = EXCLUDED.media_meta,
                entity_keys = EXCLUDED.entity_keys,
                profile_version = EXCLUDED.profile_version,
                media_fingerprint = EXCLUDED.media_fingerprint,
                is_nsfw = EXCLUDED.is_nsfw,
                has_vector = EXCLUDED.has_vector,
                tier = CASE WHEN indexed_documents.tier = 'F' THEN 'F' ELSE EXCLUDED.tier END,
                views = GREATEST(indexed_documents.views, EXCLUDED.views),
                forwards = GREATEST(indexed_documents.forwards, EXCLUDED.forwards),
                simhash = EXCLUDED.simhash,
                status = EXCLUDED.status,
                gate_reason = EXCLUDED.gate_reason,
                indexed_at = NOW()
            "#,
        )
        .bind(&doc.doc_id)
        .bind(doc.doc_kind.as_str())
        .bind(peer_ref)
        .bind(&doc.peer_username)
        .bind(&doc.peer_title)
        .bind(doc.message_id)
        .bind(&doc.url)
        .bind(&doc.title)
        .bind(&doc.body)
        .bind(&doc.media_codes)
        .bind(meta)
        .bind(doc.media_fingerprint as i64)
        .bind(doc.is_nsfw)
        .bind(doc.has_vector)
        .bind(&doc.tier)
        .bind(doc.views)
        .bind(doc.forwards)
        .bind(doc.replies)
        .bind(doc.reactions)
        .bind(doc.impressions as i64)
        .bind(doc.clicks as i64)
        .bind(doc.simhash as i64)
        .bind(if doc.status.trim().is_empty() { "indexed".to_string() } else { doc.status.clone() })
        .bind(&doc.gate_reason)
        .bind(doc.published_at)
        .bind(&doc.media_codes)
        .bind(active_profile_version())
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(())
    }

    async fn get_document(&self, doc_id: &str) -> Result<Option<IndexedDocument>> {
        let row = sqlx::query("SELECT * FROM indexed_documents WHERE doc_id = $1")
            .bind(doc_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.as_ref().map(Self::row_to_doc))
    }

    async fn list_peer_top_documents(&self, peer_id: i64, limit: usize) -> Result<Vec<IndexedDocument>> {
        let rows = sqlx::query(
            "SELECT * FROM indexed_documents WHERE peer_id = $1 AND doc_kind NOT IN ('channel','group') ORDER BY views DESC, published_at DESC LIMIT $2",
        )
        .bind(peer_id)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows.iter().map(Self::row_to_doc).collect())
    }

    async fn record_click(&self, doc_id: &str, tg_user_id: Option<i64>, kind: DocKind) -> Result<()> {
        // A click is also a taste signal: was the clicked result (or its channel) adult?
        let row = sqlx::query(
            "UPDATE indexed_documents d SET clicks = d.clicks + 1 WHERE d.doc_id = $1 \
             RETURNING d.is_nsfw OR COALESCE((SELECT p.is_nsfw FROM tg_peers p WHERE p.id = d.peer_id), FALSE) AS adult",
        )
        .bind(doc_id)
        .fetch_optional(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;

        if let Some(uid) = tg_user_id {
            let mut conn = self.redis.clone();
            let key = format!("sousou:user_pref:{uid}");
            let _: std::result::Result<i64, _> = conn.hincr(&key, kind.as_str(), 1).await;
            if let Some(adult) = row.and_then(|r| r.try_get::<bool, _>("adult").ok()) {
                let _ = self.record_adult_signal(uid, adult, if adult { 2 } else { 1 }).await;
            }
        }
        Ok(())
    }

    async fn record_adult_signal(&self, tg_user_id: i64, adult: bool, weight: u32) -> Result<()> {
        let mut conn = self.redis.clone();
        let key = format!("sousou:user_adult:{tg_user_id}");
        let _: std::result::Result<i64, _> = conn.hincr(&key, if adult { "a" } else { "c" }, weight as i64).await;
        let counts: HashMap<String, u64> = conn.hgetall(&key).await.unwrap_or_default();
        let (a, c) = (counts.get("a").copied().unwrap_or(0), counts.get("c").copied().unwrap_or(0));
        if a + c > 200 {
            let _: std::result::Result<(), _> = conn.hset_multiple(&key, &[("a", a / 2), ("c", c / 2)]).await;
        }
        Ok(())
    }

    async fn get_adult_affinity(&self, tg_user_id: i64) -> Result<f64> {
        let mut conn = self.redis.clone();
        let counts: HashMap<String, u64> = conn.hgetall(format!("sousou:user_adult:{tg_user_id}")).await.unwrap_or_default();
        let (a, c) = (counts.get("a").copied().unwrap_or(0) as f64, counts.get("c").copied().unwrap_or(0) as f64);
        Ok((a + 1.0) / (a + c + 2.0))
    }

    async fn record_impressions(&self, doc_ids: &[String]) -> Result<()> {
        if doc_ids.is_empty() {
            return Ok(());
        }
        sqlx::query("UPDATE indexed_documents SET impressions = impressions + 1 WHERE doc_id = ANY($1)")
            .bind(doc_ids)
            .execute(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(())
    }

    async fn set_document_reactions(&self, doc_id: &str, total: i32) -> Result<bool> {
        let res = sqlx::query("UPDATE indexed_documents SET reactions = $2 WHERE doc_id = $1")
            .bind(doc_id)
            .bind(total.max(0))
            .execute(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    async fn add_document_reactions(&self, doc_id: &str, delta: i32) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE indexed_documents SET reactions = GREATEST(reactions + $2, 0) WHERE doc_id = $1",
        )
        .bind(doc_id)
        .bind(delta)
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    async fn get_user_category_affinity(&self, tg_user_id: i64) -> Result<HashMap<DocKind, f64>> {
        let mut conn = self.redis.clone();
        let key = format!("sousou:user_pref:{tg_user_id}");
        let raw: HashMap<String, u64> = conn.hgetall(&key).await.unwrap_or_default();
        let total: u64 = raw.values().sum();
        if total == 0 {
            return Ok(HashMap::new());
        }
        let mut out = HashMap::new();
        for (k, v) in raw {
            if let Some(kind) = DocKind::from_str_lossy(&k) {
                out.insert(kind, v as f64 / total as f64);
            }
        }
        Ok(out)
    }

    async fn upsert_shared_index_catalog(&self, node_id: &str, catalog: &IndexCatalog) -> Result<()> {
        let value = serde_json::to_value(catalog)
            .map_err(|e| SousouError::Storage(format!("serialize index catalog failed: {e}")))?;
        sqlx::query(
            "INSERT INTO shared_index_catalogs (node_id, index_name, catalog, updated_at) \
             VALUES ($1, $2, $3, NOW()) \
             ON CONFLICT (node_id, index_name) DO UPDATE SET \
                 catalog = EXCLUDED.catalog, updated_at = NOW()",
        )
        .bind(node_id)
        .bind(&catalog.index_name)
        .bind(value)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_shared_index_splits(&self, index_name: &str) -> Result<Vec<IndexSplit>> {
        let rows = sqlx::query(
            "SELECT catalog FROM shared_index_catalogs WHERE index_name = $1 ORDER BY node_id",
        )
        .bind(index_name)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        let mut out: Vec<IndexSplit> = Vec::new();
        for row in rows {
            let value: serde_json::Value = row.get("catalog");
            let Ok(catalog) = serde_json::from_value::<IndexCatalog>(value) else {
                continue;
            };
            for split in catalog
                .active_splits
                .iter()
                .chain(catalog.active_split.iter())
            {
                if split.state.eq_ignore_ascii_case("published")
                    && !out
                        .iter()
                        .any(|s| s.split_id == split.split_id && s.node_id == split.node_id)
                {
                    out.push(split.clone());
                }
            }
        }
        Ok(out)
    }

    async fn get_shared_index_catalog(
        &self,
        node_id: &str,
        index_name: &str,
    ) -> Result<Option<IndexCatalog>> {
        let row = sqlx::query(
            "SELECT catalog FROM shared_index_catalogs WHERE node_id = $1 AND index_name = $2",
        )
        .bind(node_id)
        .bind(index_name)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.and_then(|r| {
            let value: serde_json::Value = r.get("catalog");
            serde_json::from_value::<IndexCatalog>(value).ok()
        }))
    }

}
