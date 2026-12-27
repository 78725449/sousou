//! `moderation` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl ModerationStore for PostgresRedisStorage {
    async fn create_report(&self, reporter_uid: Option<i64>, target: &str, reason: &str) -> Result<i64> {
        self.create_moderation_event(
            "report",
            reporter_uid,
            target,
            reason,
            serde_json::json!({}),
        )
        .await
    }

    async fn create_moderation_event(
        &self,
        event_type: &str,
        reporter_uid: Option<i64>,
        target: &str,
        reason: &str,
        snapshot: serde_json::Value,
    ) -> Result<i64> {
        let event_type = if event_type.trim().is_empty() {
            "report"
        } else {
            event_type.trim()
        };
        let row = sqlx::query(
            "INSERT INTO content_reports (reporter_uid, target, reason, event_type, snapshot) \
             VALUES ($1,$2,$3,$4,$5) RETURNING id",
        )
        .bind(reporter_uid)
        .bind(target)
        .bind(reason)
        .bind(event_type)
        .bind(snapshot)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.get("id"))
    }

    async fn list_reports(&self, status: Option<&str>, limit: usize) -> Result<Vec<ContentReport>> {
        let rows = sqlx::query(
            "SELECT * FROM content_reports WHERE ($1::text IS NULL OR status = $1) ORDER BY created_at DESC LIMIT $2",
        )
        .bind(status)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_report).collect())
    }

    async fn get_report(&self, id: i64) -> Result<Option<ContentReport>> {
        let row = sqlx::query("SELECT * FROM content_reports WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_report))
    }

    async fn resolve_report(&self, id: i64, status: &str, resolution: &str) -> Result<Option<ContentReport>> {
        let row = sqlx::query(
            "UPDATE content_reports SET status = $2, resolution = $3, resolved_at = NOW() WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .bind(status)
        .bind(resolution)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_report))
    }

    async fn remove_blacklist_rule(&self, id: i64) -> Result<bool> {
        let row = sqlx::query("DELETE FROM blacklist_rules WHERE id = $1 RETURNING rule_type, pattern")
            .bind(id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Ok(false);
        };
        let rule_type: String = row.get("rule_type");
        let pattern: String = row.get("pattern");
        if rule_type == "peer_id" {
            if let Ok(pid) = pattern.parse::<i64>() {
                sqlx::query("UPDATE tg_peers SET status = 'indexed', updated_at = NOW() WHERE id = $1 AND status = 'hidden'")
                    .bind(pid)
                    .execute(&self.pg)
                    .await
                    .map_err(db_err)?;
            }
        } else if rule_type == "username" {
            sqlx::query("UPDATE tg_peers SET status = 'indexed', updated_at = NOW() WHERE LOWER(username) = LOWER($1) AND status = 'hidden'")
                .bind(pattern.trim_start_matches('@'))
                .execute(&self.pg)
                .await
                .map_err(db_err)?;
        }
        Ok(true)
    }

    async fn set_peer_status(&self, peer_id: i64, status: &str) -> Result<bool> {
        let res = sqlx::query("UPDATE tg_peers SET status = $2, updated_at = NOW() WHERE id = $1")
            .bind(peer_id)
            .bind(status)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn set_document_status(&self, doc_id: &str, status: &str) -> Result<bool> {
        let res = sqlx::query("UPDATE indexed_documents SET status = $2 WHERE doc_id = $1")
            .bind(doc_id)
            .bind(status)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn hidden_document_ids(&self, doc_ids: &[String]) -> Result<std::collections::HashSet<String>> {
        if doc_ids.is_empty() {
            return Ok(Default::default());
        }
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT doc_id FROM indexed_documents WHERE doc_id = ANY($1) AND status = 'hidden'",
        )
        .bind(doc_ids)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn get_user_profiles(&self, tg_user_ids: &[i64]) -> Result<HashMap<i64, TgUserProfile>> {
        if tg_user_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query(
            "SELECT tg_user_id, username, nickname FROM tg_users WHERE tg_user_id = ANY($1)",
        )
        .bind(tg_user_ids)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        let mut out = HashMap::new();
        for r in rows {
            let uid: i64 = r.get("tg_user_id");
            out.insert(uid, TgUserProfile {
                tg_user_id: uid,
                username: r.try_get("username").unwrap_or_default(),
                nickname: r.try_get("nickname").unwrap_or_default(),
            });
        }
        Ok(out)
    }

    async fn upsert_user_profile(&self, profile: &TgUserProfile) -> Result<()> {
        sqlx::query(
            "INSERT INTO tg_users (tg_user_id, username, nickname, updated_at) VALUES ($1,$2,$3,NOW()) \
             ON CONFLICT (tg_user_id) DO UPDATE SET \
               username = CASE WHEN EXCLUDED.username <> '' THEN EXCLUDED.username ELSE tg_users.username END, \
               nickname = CASE WHEN EXCLUDED.nickname <> '' THEN EXCLUDED.nickname ELSE tg_users.nickname END, \
               updated_at = NOW()",
        )
        .bind(profile.tg_user_id)
        .bind(profile.username.trim().trim_start_matches('@'))
        .bind(profile.nickname.trim())
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn set_peer_tier(
        &self,
        peer_id: i64,
        tier: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE tg_peers SET tier = $1, tier_since = $2, updated_at = NOW() WHERE id = $3",
        )
        .bind(tier.trim().to_ascii_uppercase())
        .bind(since)
        .bind(peer_id)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn graduate_expired_newcomers(&self, cutoff: DateTime<Utc>) -> Result<usize> {
        let res = sqlx::query(
            "UPDATE tg_peers SET tier = 'E', tier_since = NOW(), updated_at = NOW() \
             WHERE tier = 'F' AND tier_since IS NOT NULL AND tier_since <= $1",
        )
        .bind(cutoff)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        let _ = sqlx::query(
            "UPDATE admission_reviews SET tier = 'E', tier_since = NOW(), updated_at = NOW() \
             WHERE tier = 'F' AND tier_since IS NOT NULL AND tier_since <= $1",
        )
        .bind(cutoff)
        .execute(&self.pg)
        .await;
        Ok(res.rows_affected() as usize)
    }

    async fn set_peer_nsfw(&self, peer_id: i64, is_nsfw: bool) -> Result<bool> {
        let r = sqlx::query("UPDATE tg_peers SET is_nsfw = $2 WHERE id = $1")
            .bind(peer_id)
            .bind(is_nsfw)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(r.rows_affected() > 0)
    }

    async fn set_peer_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool> {
        let res = sqlx::query("UPDATE tg_peers SET category_id = $2, updated_at = NOW() WHERE id = $1")
            .bind(peer_id)
            .bind(category_id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn set_peer_type(&self, peer_id: i64, peer_type: &str) -> Result<bool> {
        let res = sqlx::query("UPDATE tg_peers SET peer_type = $2, updated_at = NOW() WHERE id = $1")
            .bind(peer_id)
            .bind(peer_type)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn set_peer_hot_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool> {
        let res = sqlx::query("UPDATE tg_peers SET hot_category_id = $2, updated_at = NOW() WHERE id = $1")
            .bind(peer_id)
            .bind(category_id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn find_peer_by_username(&self, username: &str) -> Result<Option<TgPeer>> {
        let row = sqlx::query("SELECT * FROM tg_peers WHERE LOWER(username) = LOWER($1) LIMIT 1")
            .bind(username.trim_start_matches('@'))
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_peer))
    }

    async fn peer_content_stats(&self) -> Result<HashMap<i64, ContentStats>> {
        let rows = sqlx::query(
            "SELECT peer_id, COUNT(*) FILTER (WHERE NOT is_card) AS posts, \
                    COUNT(*) FILTER (WHERE NOT is_card AND (char_length(body) >= 30 OR doc_kind IN ('video','photo','file','audio','article'))) AS substantive, \
                    MAX(published_at) FILTER (WHERE NOT is_card) AS last_post, \
                    COALESCE(AVG(views) FILTER (WHERE NOT is_card), 0)::float8 AS avg_views, \
                    COUNT(*) FILTER (WHERE NOT is_card AND indexed_at - published_at >= INTERVAL '24 hours') AS mature_posts, \
                    COALESCE(AVG(views) FILTER (WHERE NOT is_card AND indexed_at - published_at >= INTERVAL '24 hours'), 0)::float8 AS mature_avg_views, \
                    COALESCE(SUM(impressions), 0)::bigint AS impressions, COALESCE(SUM(clicks), 0)::bigint AS clicks \
             FROM (SELECT *, doc_kind IN ('channel','group') AS is_card FROM indexed_documents WHERE peer_id IS NOT NULL) d \
             GROUP BY peer_id",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        // Decoded with try_get: documents without a peer (peer_id NULL) once panicked here.
        Ok(rows
            .iter()
            .filter_map(|r| {
                Some((
                    r.try_get::<i64, _>("peer_id").ok()?,
                    ContentStats {
                        posts: r.try_get::<i64, _>("posts").ok()? as usize,
                        substantive: r.try_get::<i64, _>("substantive").ok()? as usize,
                        last_post: r.try_get("last_post").ok().flatten(),
                        avg_post_views: r.try_get("avg_views").unwrap_or(0.0),
                        mature_posts: r.try_get::<i64, _>("mature_posts").unwrap_or(0) as usize,
                        mature_avg_views: r.try_get("mature_avg_views").unwrap_or(0.0),
                        impressions: r.try_get::<i64, _>("impressions").unwrap_or(0).max(0) as u64,
                        clicks: r.try_get::<i64, _>("clicks").unwrap_or(0).max(0) as u64,
                    },
                ))
            })
            .collect())
    }

    async fn peer_document_stats(
        &self,
        peer_ids: Option<&[i64]>,
    ) -> Result<HashMap<i64, PeerDocumentStats>> {
        if peer_ids.is_some_and(|ids| ids.is_empty()) {
            return Ok(HashMap::new());
        }
        let count_rows = sqlx::query(
            "SELECT peer_id, \
                    COUNT(*) FILTER (WHERE status = 'indexed') AS indexed_docs, \
                    COUNT(*) FILTER (WHERE status = 'hidden') AS hidden_docs \
             FROM indexed_documents \
             WHERE peer_id IS NOT NULL AND ($1::bigint[] IS NULL OR peer_id = ANY($1)) \
             GROUP BY peer_id",
        )
        .bind(peer_ids)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        let mut out: HashMap<i64, PeerDocumentStats> = count_rows
            .iter()
            .filter_map(|row| {
                Some((
                    row.try_get::<i64, _>("peer_id").ok()?,
                    PeerDocumentStats {
                        indexed_docs: row
                            .try_get::<i64, _>("indexed_docs")
                            .unwrap_or(0)
                            .max(0) as u64,
                        hidden_docs: row
                            .try_get::<i64, _>("hidden_docs")
                            .unwrap_or(0)
                            .max(0) as u64,
                        ..Default::default()
                    },
                ))
            })
            .collect();
        let latest_rows = sqlx::query(
            "SELECT DISTINCT ON (peer_id) peer_id, published_at, message_id \
             FROM indexed_documents \
             WHERE peer_id IS NOT NULL AND status = 'indexed' \
               AND doc_kind NOT IN ('channel', 'group') \
               AND ($1::bigint[] IS NULL OR peer_id = ANY($1)) \
             ORDER BY peer_id, published_at DESC, message_id DESC NULLS LAST",
        )
        .bind(peer_ids)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        for row in latest_rows {
            let Ok(peer_id) = row.try_get::<i64, _>("peer_id") else {
                continue;
            };
            if let Some(stats) = out.get_mut(&peer_id) {
                stats.latest_post_at = row.try_get("published_at").ok().flatten();
                stats.latest_message_id = row.try_get("message_id").ok().flatten();
            }
        }
        Ok(out)
    }

    async fn peer_first_indexed(&self, peer_ids: &[i64]) -> Result<HashMap<i64, DateTime<Utc>>> {
        if peer_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query(
            "SELECT peer_id, MIN(indexed_at) AS first_indexed FROM indexed_documents \
             WHERE peer_id = ANY($1) GROUP BY peer_id",
        )
        .bind(peer_ids)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .filter_map(|r| {
                let peer_id: i64 = r.try_get("peer_id").ok()?;
                let at: DateTime<Utc> = r.try_get("first_indexed").ok()?;
                Some((peer_id, at))
            })
            .collect())
    }

    async fn update_peer_quality(&self, updates: &[(i64, f64)]) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let ids: Vec<i64> = updates.iter().map(|u| u.0).collect();
        let scores: Vec<f64> = updates.iter().map(|u| u.1).collect();
        sqlx::query(
            "UPDATE tg_peers p SET quality_score = u.q FROM UNNEST($1::bigint[], $2::float8[]) AS u(id, q) WHERE p.id = u.id",
        )
        .bind(&ids)
        .bind(&scores)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_documents_by_simhash(&self, simhash: u64) -> Result<Vec<IndexedDocument>> {
        let rows = sqlx::query(
            "SELECT * FROM indexed_documents WHERE simhash = $1 AND peer_id IS NOT NULL AND doc_kind NOT IN ('channel','group') LIMIT 500",
        )
        .bind(simhash as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_doc).collect())
    }

    async fn cross_posted_simhashes(&self, min_peers: usize) -> Result<Vec<u64>> {
        let rows = sqlx::query(
            "SELECT simhash FROM indexed_documents WHERE simhash <> 0 AND peer_id IS NOT NULL AND doc_kind NOT IN ('channel','group') \
             GROUP BY simhash HAVING COUNT(DISTINCT peer_id) >= $1",
        )
        .bind(min_peers as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(|r| r.get::<i64, _>("simhash") as u64).collect())
    }

    async fn find_peers_by_title(&self, title: &str) -> Result<Vec<TgPeer>> {
        let rows = sqlx::query("SELECT * FROM tg_peers WHERE title = $1 LIMIT 20")
            .bind(title)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_peer).collect())
    }

    async fn record_peer_review(&self, r: &PeerReview) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO peer_reviews (peer_id, verdict, reason_code, source, note, reviewed_at)
            VALUES ($1, $2, $3, $4, $5, NOW())
            ON CONFLICT (peer_id) DO UPDATE SET
                verdict = EXCLUDED.verdict, reason_code = EXCLUDED.reason_code,
                source = EXCLUDED.source, note = EXCLUDED.note, reviewed_at = NOW()
            "#,
        )
        .bind(r.peer_id)
        .bind(&r.verdict)
        .bind(&r.reason_code)
        .bind(&r.source)
        .bind(r.note.chars().take(500).collect::<String>())
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get_peer_review(&self, peer_id: i64) -> Result<Option<PeerReview>> {
        let row = sqlx::query("SELECT * FROM peer_reviews WHERE peer_id = $1")
            .bind(peer_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.map(|r| PeerReview {
            peer_id: r.get("peer_id"),
            verdict: r.get("verdict"),
            reason_code: r.get("reason_code"),
            source: r.get("source"),
            note: r.get("note"),
            reviewed_at: r.get("reviewed_at"),
        }))
    }

    async fn list_peer_document_ids(&self, peer_id: i64) -> Result<Vec<String>> {
        let rows = sqlx::query("SELECT doc_id FROM indexed_documents WHERE peer_id = $1")
            .bind(peer_id)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(|r| r.get("doc_id")).collect())
    }

    async fn delete_documents(&self, doc_ids: &[String]) -> Result<usize> {
        if doc_ids.is_empty() {
            return Ok(0);
        }
        let res = sqlx::query("DELETE FROM indexed_documents WHERE doc_id = ANY($1)")
            .bind(doc_ids)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() as usize)
    }

    async fn search_peers_admin(
        &self,
        query: Option<&str>,
        status: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<PeerAdminView>> {
        let q = query.map(str::trim).filter(|q| !q.is_empty());
        let exact_id = q.and_then(|q| q.parse::<i64>().ok());
        let pattern = q.map(|q| format!("%{}%", escape_like(q.trim_start_matches('@'))));
        let rows = sqlx::query(
            r#"
            SELECT p.*, p.category_id AS p_category_id, p.hot_category_id AS p_hot_category_id,
                   (SELECT COUNT(*) FROM indexed_documents d WHERE d.peer_id = p.id) AS doc_count,
                   r.verdict AS r_verdict, r.reason_code AS r_reason, r.source AS r_source,
                   r.note AS r_note, r.reviewed_at AS r_at
            FROM tg_peers p
            LEFT JOIN peer_reviews r ON r.peer_id = p.id
            WHERE ($1::text IS NULL
                    OR LOWER(p.title) LIKE LOWER($1) ESCAPE '\'
                    OR LOWER(COALESCE(p.username, '')) LIKE LOWER($1) ESCAPE '\'
                    OR p.id = $2)
              AND ($3::text IS NULL OR p.status = $3)
            ORDER BY p.updated_at DESC
            LIMIT $4 OFFSET $5
            "#,
        )
        .bind(pattern)
        .bind(exact_id)
        .bind(status)
        .bind(limit as i64)
        .bind(offset as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| PeerAdminView {
                peer: Self::row_to_peer(r),
                doc_count: r.get("doc_count"),
                category_id: r.try_get::<Option<i64>, _>("p_category_id").unwrap_or(None),
                hot_category_id: r.try_get::<Option<i64>, _>("p_hot_category_id").unwrap_or(None),
                review: r.get::<Option<String>, _>("r_verdict").map(|verdict| PeerReview {
                    peer_id: r.get("id"),
                    verdict,
                    reason_code: r.get("r_reason"),
                    source: r.get("r_source"),
                    note: r.get("r_note"),
                    reviewed_at: r.get("r_at"),
                }),
            })
            .collect())
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

impl PostgresRedisStorage {
    fn row_to_report(r: &sqlx::postgres::PgRow) -> ContentReport {
        ContentReport {
            id: r.get("id"),
            reporter_uid: r.get("reporter_uid"),
            target: r.get("target"),
            reason: r.get("reason"),
            status: r.get("status"),
            resolution: r.get("resolution"),
            created_at: r.get("created_at"),
            resolved_at: r.get("resolved_at"),
            event_type: r
                .try_get::<String, _>("event_type")
                .unwrap_or_else(|_| "report".to_string()),
            snapshot: r
                .try_get::<serde_json::Value, _>("snapshot")
                .unwrap_or_else(|_| serde_json::json!({})),
        }
    }

}
