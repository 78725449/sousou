//! `admission` 域（PostgresRedisStorage）—— 从 pg_redis.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl AdmissionStore for PostgresRedisStorage {
    async fn upsert_admission_review(&self, review: &AdmissionReview) -> Result<AdmissionReview> {
        let flow = if review.flow_status.is_empty() { "pending_review" } else { review.flow_status.as_str() };
        let tier = review.tier.trim().to_ascii_uppercase();
        let origin = if review.origin.trim().is_empty() { "user_submit" } else { review.origin.as_str() };
        let row = sqlx::query(
            r#"
            INSERT INTO admission_reviews (
                chat_id, chat_username, chat_title, kind, origin, submitted_by, member_count,
                bot_admin, flow_status, tier, tier_since, review_note, reviewed_by, reviewed_at,
                source_bot_username, ai_result, human_result, snapshot, updated_at
            )
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,NOW())
            ON CONFLICT (chat_id) DO UPDATE SET
                chat_username = EXCLUDED.chat_username,
                chat_title = EXCLUDED.chat_title,
                kind = EXCLUDED.kind,
                origin = EXCLUDED.origin,
                submitted_by = EXCLUDED.submitted_by,
                member_count = EXCLUDED.member_count,
                bot_admin = EXCLUDED.bot_admin,
                flow_status = EXCLUDED.flow_status,
                tier = EXCLUDED.tier,
                tier_since = EXCLUDED.tier_since,
                review_note = EXCLUDED.review_note,
                reviewed_by = EXCLUDED.reviewed_by,
                reviewed_at = EXCLUDED.reviewed_at,
                source_bot_username = EXCLUDED.source_bot_username,
                ai_result = EXCLUDED.ai_result,
                human_result = EXCLUDED.human_result,
                snapshot = EXCLUDED.snapshot,
                updated_at = NOW()
            RETURNING *
            "#,
        )
        .bind(review.chat_id)
        .bind(&review.chat_username)
        .bind(&review.chat_title)
        .bind(&review.kind)
        .bind(origin)
        .bind(review.submitted_by)
        .bind(review.member_count)
        .bind(review.bot_admin)
        .bind(flow)
        .bind(&tier)
        .bind(review.tier_since)
        .bind(&review.review_note)
        .bind(review.reviewed_by)
        .bind(review.reviewed_at)
        .bind(&review.source_bot_username)
        .bind(&review.ai_result)
        .bind(&review.human_result)
        .bind(&review.snapshot)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_admission_review(&row))
    }

    async fn get_admission_review(&self, id: i64) -> Result<Option<AdmissionReview>> {
        let row = sqlx::query("SELECT * FROM admission_reviews WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_admission_review))
    }

    async fn get_admission_review_by_chat(&self, chat_id: i64) -> Result<Option<AdmissionReview>> {
        let row = sqlx::query("SELECT * FROM admission_reviews WHERE chat_id = $1")
            .bind(chat_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_admission_review))
    }

    async fn list_admission_reviews(
        &self,
        status: Option<&str>,
        kind: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AdmissionReview>> {
        let rows = sqlx::query(
            r#"
            SELECT * FROM admission_reviews
            WHERE ($1::text IS NULL OR flow_status = $1 OR UPPER(tier) = UPPER($1))
              AND ($2::text IS NULL OR kind = $2)
            ORDER BY updated_at DESC, id DESC
            LIMIT $3 OFFSET $4
            "#,
        )
        .bind(status)
        .bind(kind)
        .bind(limit as i64)
        .bind(offset as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_admission_review).collect())
    }

    async fn review_admission(
        &self,
        id: i64,
        flow_status: &str,
        tier: &str,
        note: &str,
        reviewed_by: i64,
        human_result: Option<&serde_json::Value>,
    ) -> Result<Option<AdmissionReview>> {
        let tier = tier.trim().to_ascii_uppercase();
        let row = sqlx::query(
            r#"
            UPDATE admission_reviews
            SET flow_status = $2, tier = $3,
                tier_since = CASE WHEN $3 = '' THEN NULL ELSE NOW() END,
                review_note = $4, reviewed_by = $5, reviewed_at = NOW(),
                human_result = COALESCE($6::jsonb, human_result), updated_at = NOW()
            WHERE id = $1
            RETURNING *
            "#,
        )
        .bind(id)
        .bind(flow_status)
        .bind(&tier)
        .bind(note)
        .bind(reviewed_by)
        .bind(human_result)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_admission_review))
    }

    async fn peer_window_stats(
        &self,
        peer_ids: &[i64],
        days: i32,
    ) -> Result<HashMap<i64, PeerWindowStats>> {
        if peer_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut out: HashMap<i64, PeerWindowStats> = HashMap::new();
        let rows = sqlx::query(
            r#"
            SELECT peer_id,
                   COUNT(*)::bigint AS posts,
                   COALESCE(SUM(views), 0)::bigint AS views,
                   COALESCE(SUM(forwards), 0)::bigint AS forwards,
                   COALESCE(SUM(replies), 0)::bigint AS replies
            FROM indexed_documents
            WHERE peer_id = ANY($1)
              AND published_at >= NOW() - ($2::int * INTERVAL '1 day')
            GROUP BY peer_id
            "#,
        )
        .bind(peer_ids)
        .bind(days)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        for r in &rows {
            let peer_id: i64 = r.get("peer_id");
            out.insert(
                peer_id,
                PeerWindowStats {
                    peer_id,
                    posts: r.get("posts"),
                    views: r.get("views"),
                    forwards: r.get("forwards"),
                    replies: r.get("replies"),
                    searches: 0,
                },
            );
        }
        let rows = sqlx::query(
            r#"
            SELECT source_group_id AS peer_id, COUNT(*)::bigint AS searches
            FROM search_logs
            WHERE source_group_id = ANY($1)
              AND created_at >= NOW() - ($2::int * INTERVAL '1 day')
            GROUP BY source_group_id
            "#,
        )
        .bind(peer_ids)
        .bind(days)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        for r in &rows {
            let peer_id: i64 = r.get("peer_id");
            out.entry(peer_id)
                .or_insert_with(|| PeerWindowStats { peer_id, ..Default::default() })
                .searches = r.get("searches");
        }
        Ok(out)
    }

    async fn peer_daily_stats(
        &self,
        peer_ids: &[i64],
        days: i32,
    ) -> Result<HashMap<i64, Vec<PeerDayStats>>> {
        if peer_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut out: HashMap<i64, std::collections::BTreeMap<chrono::NaiveDate, PeerDayStats>> =
            HashMap::new();
        let rows = sqlx::query(
            r#"
            SELECT peer_id, (published_at AT TIME ZONE 'Asia/Shanghai')::date AS day,
                   COUNT(*)::bigint AS posts,
                   COALESCE(SUM(views), 0)::bigint AS views,
                   COALESCE(SUM(forwards), 0)::bigint AS forwards,
                   COALESCE(SUM(replies), 0)::bigint AS replies
            FROM indexed_documents
            WHERE peer_id = ANY($1)
              AND published_at >= NOW() - ($2::int * INTERVAL '1 day')
            GROUP BY peer_id, day
            ORDER BY day ASC
            "#,
        )
        .bind(peer_ids)
        .bind(days)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        for r in &rows {
            let peer_id: i64 = r.get("peer_id");
            let day: chrono::NaiveDate = r.get("day");
            out.entry(peer_id)
                .or_default()
                .entry(day)
                .or_insert_with(|| PeerDayStats {
                    day,
                    ..Default::default()
                })
                .posts = r.get("posts");
            let entry = out.get_mut(&peer_id).unwrap().get_mut(&day).unwrap();
            entry.views = r.get("views");
            entry.forwards = r.get("forwards");
            entry.replies = r.get("replies");
        }
        let rows = sqlx::query(
            r#"
            SELECT source_group_id AS peer_id, (created_at AT TIME ZONE 'Asia/Shanghai')::date AS day,
                   COUNT(*)::bigint AS searches
            FROM search_logs
            WHERE source_group_id = ANY($1)
              AND created_at >= NOW() - ($2::int * INTERVAL '1 day')
            GROUP BY peer_id, day
            "#,
        )
        .bind(peer_ids)
        .bind(days)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        for r in &rows {
            let peer_id: i64 = r.get("peer_id");
            let day: chrono::NaiveDate = r.get("day");
            out.entry(peer_id)
                .or_default()
                .entry(day)
                .or_insert_with(|| PeerDayStats {
                    day,
                    ..Default::default()
                })
                .searches = r.get("searches");
        }
        Ok(out
            .into_iter()
            .map(|(peer_id, days)| (peer_id, days.into_values().collect()))
            .collect())
    }

    async fn list_documents_admin(
        &self,
        kinds: &[DocKind],
        limit: usize,
        offset: usize,
    ) -> Result<Vec<IndexedDocument>> {
        let rows = if kinds.is_empty() {
            sqlx::query("SELECT * FROM indexed_documents ORDER BY indexed_at DESC, doc_id DESC LIMIT $1 OFFSET $2")
                .bind(limit as i64)
                .bind(offset as i64)
                .fetch_all(&self.pg)
                .await
                .map_err(db_err)?
        } else {
            let kind_names: Vec<String> = kinds.iter().map(|k| k.as_str().to_string()).collect();
            sqlx::query("SELECT * FROM indexed_documents WHERE doc_kind = ANY($1) ORDER BY indexed_at DESC, doc_id DESC LIMIT $2 OFFSET $3")
                .bind(kind_names)
                .bind(limit as i64)
                .bind(offset as i64)
                .fetch_all(&self.pg)
                .await
                .map_err(db_err)?
        };
        Ok(rows.iter().map(Self::row_to_doc).collect())
    }

}

// --- 本域专用的行映射（§3.3：row → model 写在所属域文件里）---

fn row_to_admission_review(r: &sqlx::postgres::PgRow) -> AdmissionReview {
    AdmissionReview {
        id: r.get("id"),
        chat_id: r.get("chat_id"),
        chat_username: r.get("chat_username"),
        chat_title: r.get("chat_title"),
        kind: r.get("kind"),
        origin: r.try_get("origin").unwrap_or_else(|_| "user_submit".to_string()),
        submitted_by: r.get("submitted_by"),
        member_count: r.get("member_count"),
        bot_admin: r.get("bot_admin"),
        flow_status: r.get("flow_status"),
        tier: r.try_get("tier").unwrap_or_default(),
        tier_since: r.try_get("tier_since").ok().flatten(),
        review_note: r.try_get("review_note").unwrap_or_default(),
        reviewed_by: r.try_get("reviewed_by").ok().flatten(),
        reviewed_at: r.try_get("reviewed_at").ok().flatten(),
        created_at: r.try_get("created_at").ok().flatten(),
        updated_at: r.try_get("updated_at").ok().flatten(),
        source_bot_username: r.try_get("source_bot_username").unwrap_or_default(),
        ai_result: r.try_get("ai_result").unwrap_or_else(|_| serde_json::json!({})),
        human_result: r.try_get("human_result").unwrap_or_else(|_| serde_json::json!({})),
        snapshot: r.try_get("snapshot").unwrap_or_else(|_| serde_json::json!({})),
    }
}
