//! PG 行映射（跨域共享部分）：多个域都会用到的 `row_to_*`。
//!
//! §3.3：行映射写在所属域文件里；只有**跨域**共用的才留在本文件。

use super::*;

pub(super) fn row_to_bot_instance(r: &sqlx::postgres::PgRow) -> BotInstance {
    let drift_json: serde_json::Value = r
        .try_get("profile_drift")
        .unwrap_or_else(|_| serde_json::json!([]));
    let profile_mode: String = r
        .try_get("profile_mode")
        .unwrap_or_else(|_| "full_access".to_string());
    BotInstance {
        bot_username: r.get("bot_username"),
        bot_id: r.try_get::<Option<i64>, _>("bot_id").ok().flatten(),
        owner_tg_uid: r.try_get::<Option<i64>, _>("owner_tg_uid").ok().flatten(),
        bot_name: r.try_get::<String, _>("bot_name").unwrap_or_default(),
        token_cipher: r.try_get::<String, _>("token_cipher").unwrap_or_default(),
        token_masked: r.get("token_masked"),
        profile_mode: BotProfileMode::from_db(&profile_mode),
        companion_bot_username: r.try_get("companion_bot_username").ok().flatten(),
        parent_bot_username: r.try_get("parent_bot_username").ok().flatten(),
        is_active: r.try_get::<bool, _>("is_active").unwrap_or(true),
        profile_aligned: r.try_get::<bool, _>("profile_aligned").unwrap_or(true),
        profile_drift: serde_json::from_value(drift_json).unwrap_or_default(),
        revenue_enabled: r.try_get::<bool, _>("revenue_enabled").unwrap_or(true),
        last_profile_check_at: r.try_get("last_profile_check_at").ok().flatten(),
        last_seen_at: r.try_get("last_seen_at").ok().flatten(),
        total_queries: r.try_get::<i64, _>("total_queries").unwrap_or(0),
        created_at: r.try_get("created_at").unwrap_or_else(|_| Utc::now()),
        updated_at: r.try_get("updated_at").unwrap_or_else(|_| Utc::now()),
    }
}

pub(super) fn row_to_crawl_meta(value: serde_json::Value) -> CrawlMeta {
    serde_json::from_value(value).unwrap_or_default()
}

impl PostgresRedisStorage {
    pub(super) fn row_to_search_task(r: &sqlx::postgres::PgRow) -> SearchTask {
        SearchTask {
            id: r.get("id"),
            query_token: r.try_get("query_token").unwrap_or_default(),
            entry_kind: r.try_get("entry_kind").unwrap_or_default(),
            traffic_token: r.try_get("traffic_token").ok().flatten(),
            bot_id: r.try_get("bot_id").unwrap_or(0),
            bot_username: r.try_get("bot_username").unwrap_or_default(),
            chat_id: r.try_get("chat_id").unwrap_or(0),
            chat_title: r.try_get("chat_title").unwrap_or_default(),
            source_group_id: r.try_get("source_group_id").ok().flatten(),
            tg_user_id: r.try_get("tg_user_id").ok().flatten(),
            user_name: r.try_get("user_name").unwrap_or_default(),
            keyword: r.get("keyword"),
            filters: r.try_get("filters").unwrap_or_else(|_| serde_json::json!({})),
            status: r.get("status"),
            result_count: r.try_get("result_count").unwrap_or(0),
            latency_ms: r.try_get("latency_ms").unwrap_or(0),
            message_id: r.try_get("message_id").ok().flatten(),
            revision: r.try_get("revision").unwrap_or(0),
            interaction_count: r.try_get("interaction_count").unwrap_or(0),
            last_interaction_at: r.try_get("last_interaction_at").ok().flatten(),
            error: r.try_get("error").unwrap_or_default(),
            expires_at: r.try_get("expires_at").ok().flatten(),
            created_at: r.try_get("created_at").ok().flatten(),
            updated_at: r.try_get("updated_at").ok().flatten(),
            finished_at: r.try_get("finished_at").ok().flatten(),
        }
    }

    pub(super) fn row_to_traffic_event(r: &sqlx::postgres::PgRow) -> TrafficEvent {
        TrafficEvent {
            id: r.get("id"),
            event_type: r.get("event_type"),
            occurred_at: r.try_get("occurred_at").ok().flatten(),
            received_at: r.try_get("received_at").ok().flatten(),
            tg_user_id: r.try_get("tg_user_id").ok().flatten(),
            identity_source: r.try_get("identity_source").unwrap_or_default(),
            traffic_token: r.try_get("traffic_token").ok().flatten(),
            search_task_id: r.try_get("search_task_id").ok().flatten(),
            order_id: r.try_get("order_id").ok().flatten(),
            campaign_id: r.try_get("campaign_id").ok().flatten(),
            entry_kind: r.try_get("entry_kind").unwrap_or_default(),
            surface: r.try_get("surface").unwrap_or_default(),
            bot_username: r.try_get("bot_username").unwrap_or_default(),
            source_chat_id: r.try_get("source_chat_id").ok().flatten(),
            source_group_id: r.try_get("source_group_id").ok().flatten(),
            target_kind: r.try_get("target_kind").unwrap_or_default(),
            target_ref: r.try_get("target_ref").unwrap_or_default(),
            target_url: r.try_get("target_url").unwrap_or_default(),
            placement: r.try_get("placement").unwrap_or_default(),
            rank_position: r.try_get::<Option<i16>, _>("rank_position").ok().flatten().map(i32::from),
            query_norm: r.try_get("query_norm").unwrap_or_default(),
            matched_keyword_norm: r.try_get("matched_keyword_norm").unwrap_or_default(),
            attribution_level: r.try_get("attribution_level").unwrap_or_default(),
            meta: r.try_get("meta").unwrap_or_else(|_| serde_json::json!({})),
            dedupe_key: r.try_get("dedupe_key").ok().flatten(),
        }
    }

    pub(super) fn row_to_peer(row: &sqlx::postgres::PgRow) -> TgPeer {
        TgPeer {
            id: row.get("id"),
            username: row.get("username"),
            invite_hash: row.get("invite_hash"),
            peer_type: row.get("peer_type"),
            title: row.get("title"),
            about: row.get("about"),
            member_count: row.get("member_count"),
            online_count: row.get("online_count"),
            avg_views: row.get("avg_views"),
            active_posters_ratio: row.get("active_posters_ratio"),
            tgcred_score: row.get("tgcred_score"),
            quality_score: row.try_get("quality_score").unwrap_or(0.5),
            impersonation_risk: row.get("impersonation_risk"),
            is_nsfw: row.get("is_nsfw"),
            simhash: row.get::<i64, _>("simhash") as u64,
            status: row.get("status"),
            tier: row.try_get("tier").unwrap_or_default(),
            tier_since: row.try_get("tier_since").ok().flatten(),
            resident_account_id: row.get("resident_account_id"),
            last_crawled_msg_id: row.get("last_crawled_msg_id"),
            last_message_at: row.get("last_message_at"),
            updated_at: row.get("updated_at"),
        }
    }

    pub(super) fn row_to_ad(r: &sqlx::postgres::PgRow) -> AdCampaign {
        AdCampaign {
            id: r.get("id"),
            owner_tg_uid: r.get("owner_tg_uid"),
            advertiser: r.get("advertiser"),
            placement: r.get("placement"),
            keywords: r.get("keywords"),
            match_mode: r.get("match_mode"),
            title: r.get("title"),
            target_url: r.get("target_url"),
            is_nsfw: r.get("is_nsfw"),
            bid_cpm_cents: r.get("bid_cpm_cents"),
            daily_budget_cents: r.get("daily_budget_cents"),
            spent_today_cents: r.get("spent_today_cents"),
            impressions: r.get::<i64, _>("impressions") as u64,
            clicks: r.get::<i64, _>("clicks") as u64,
            audit_status: r.get("audit_status"),
            is_active: r.get("is_active"),
            total_spent_cents: r.get("total_spent_cents"),
            review_note: r.get("review_note"),
            prepaid: r.try_get("prepaid").unwrap_or(false),
            order_id: r.try_get("order_id").ok().flatten(),
        }
    }

    pub(super) fn row_to_ad_slot(r: &sqlx::postgres::PgRow) -> AdSlot {
        let rank_prices_cents = r
            .try_get::<serde_json::Value, _>("rank_prices_cents")
            .ok()
            .and_then(|v| serde_json::from_value::<Vec<i64>>(v).ok())
            .unwrap_or_default();
        AdSlot {
            id: r.get("id"),
            slot_key: r.get("slot_key"),
            name: r.get("name"),
            kind: r.get("kind"),
            description: r.try_get("description").unwrap_or_default(),
            price_cents: r.get("price_cents"),
            duration_days: r.get("duration_days"),
            capacity: r.get("capacity"),
            target_chat: r.try_get("target_chat").unwrap_or_default(),
            revenue_share_bps: r.try_get("revenue_share_bps").unwrap_or(0),
            rank_prices_cents,
            enabled: r.get("enabled"),
        }
    }

    pub(super) fn row_to_ad_order(r: &sqlx::postgres::PgRow) -> AdOrder {
        AdOrder {
            id: r.get("id"),
            owner_tg_uid: r.get("owner_tg_uid"),
            slot_id: r.get("slot_id"),
            request_key: r.try_get("request_key").unwrap_or_default(),
            slot_name: r.get("slot_name"),
            kind: r.get("kind"),
            price_cents: r.get("price_cents"),
            duration_days: r.get("duration_days"),
            target_chat: r.try_get("target_chat").unwrap_or_default(),
            rank_position: r
                .try_get::<Option<i16>, _>("rank_position")
                .ok()
                .flatten()
                .map(i32::from),
            quote_expires_at: r.try_get("quote_expires_at").ok().flatten(),
            quote_snapshot: r
                .try_get::<serde_json::Value, _>("quote_snapshot")
                .unwrap_or_else(|_| serde_json::json!({})),
            title: r.get("title"),
            target_url: r.get("target_url"),
            keyword: r.try_get("keyword").unwrap_or_default(),
            content: r.try_get("content").unwrap_or_default(),
            match_mode: r.try_get("match_mode").unwrap_or_else(|_| "broad".to_string()),
            is_nsfw: r.try_get("is_nsfw").unwrap_or(false),
            revenue_share_bps: r.try_get("revenue_share_bps").unwrap_or(0),
            status: r.get("status"),
            review_note: r.try_get("review_note").unwrap_or_default(),
            reviewed_at: r.try_get("reviewed_at").ok().flatten(),
            starts_at: r.try_get("starts_at").ok().flatten(),
            ends_at: r.try_get("ends_at").ok().flatten(),
            delivered_at: r.try_get("delivered_at").ok().flatten(),
            delivery_message_id: r.try_get("delivery_message_id").ok().flatten(),
            delivery_error: r.try_get("delivery_error").unwrap_or_default(),
            refunded_at: r.try_get("refunded_at").ok().flatten(),
            created_at: r.try_get("created_at").ok().flatten(),
            updated_at: r.try_get("updated_at").ok().flatten(),
        }
    }

    pub(super) fn row_to_wallet(r: &sqlx::postgres::PgRow) -> WalletAccount {
        WalletAccount {
            tg_user_id: r.get("tg_user_id"),
            ad_balance_cents: r.get("ad_balance_cents"),
            earning_balance_cents: r.get("earning_balance_cents"),
            total_recharged_cents: r.get("total_recharged_cents"),
            total_earned_cents: r.get("total_earned_cents"),
        }
    }

    pub(super) fn row_to_doc(row: &sqlx::postgres::PgRow) -> IndexedDocument {
        let kind_str: String = row.get("doc_kind");
        let meta_val: serde_json::Value = row.get("media_meta");
        let media_meta: MediaMeta = serde_json::from_value(meta_val).unwrap_or_default();
        IndexedDocument {
            doc_id: row.get("doc_id"),
            doc_kind: DocKind::from_str_lossy(&kind_str).unwrap_or(DocKind::Post),
            peer_id: row.get::<Option<i64>, _>("peer_id").unwrap_or(0),
            peer_username: row.get("peer_username"),
            peer_title: row.get("peer_title"),
            message_id: row.get("message_id"),
            url: row.get("url"),
            title: row.get("title"),
            body: row.get("body"),
            media_codes: row.get("media_codes"),
            media_meta,
            media_fingerprint: row.get::<i64, _>("media_fingerprint") as u64,
            is_nsfw: row.get("is_nsfw"),
            has_vector: row.get("has_vector"),
            tier: row.try_get("tier").unwrap_or_default(),
            views: row.get("views"),
            forwards: row.get("forwards"),
            replies: row.get("replies"),
            reactions: row.try_get("reactions").unwrap_or(0),
            impressions: row.get::<i64, _>("impressions") as u64,
            clicks: row.get::<i64, _>("clicks") as u64,
            simhash: row.get::<i64, _>("simhash") as u64,
            status: row.try_get("status").unwrap_or_else(|_| "indexed".to_string()),
            gate_reason: row.try_get("gate_reason").unwrap_or_default(),
            published_at: row.get("published_at"),
            indexed_at: row.get("indexed_at"),
        }
    }

}