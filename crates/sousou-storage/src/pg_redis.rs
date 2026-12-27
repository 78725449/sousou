use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use redis::AsyncCommands;
use redis::aio::ConnectionManager;
use sousou_core::*;
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgPool, Row};
use std::collections::HashMap;
use std::time::Duration;

const INIT_SQL: &str = include_str!("../../../migrations/0001_init.sql");
const ADMIN_CONSOLE_SQL: &str = include_str!("../../../migrations/0002_admin_console.sql");
const PEER_REVIEWS_SQL: &str = include_str!("../../../migrations/0003_peer_reviews.sql");
const PEER_TITLE_INDEX_SQL: &str = include_str!("../../../migrations/0004_peer_title_index.sql");
const DOC_SIMHASH_INDEX_SQL: &str = include_str!("../../../migrations/0005_doc_simhash_index.sql");
const PEER_QUALITY_SQL: &str = include_str!("../../../migrations/0006_peer_quality.sql");
const PAYMENT_ORDERS_SQL: &str = include_str!("../../../migrations/0007_payment_orders.sql");
const GENERALIZE_SQL: &str = include_str!("../../../migrations/0008_generalize.sql");
const DIMENSIONS_SQL: &str = include_str!("../../../migrations/0009_dimensions.sql");
const BRANCHES_SQL: &str = include_str!("../../../migrations/0010_branches.sql");
const KEYWORDS_SQL: &str = include_str!("../../../migrations/0011_keywords.sql");
const GROUP_MODULES_SQL: &str = include_str!("../../../migrations/0012_group_modules.sql");
const SEARCH_LOG_FIELDS_SQL: &str = include_str!("../../../migrations/0013_search_logs_fields.sql");
const KIND_FACETS_SQL: &str = include_str!("../../../migrations/0014_kind_facets.sql");
const DISCOVERY_LINKS_SQL: &str = include_str!("../../../migrations/0015_discovery_links.sql");
const FEDERATION_NODES_SQL: &str = include_str!("../../../migrations/0016_federation_nodes.sql");
const MENU_RANKINGS_SQL: &str = include_str!("../../../migrations/0017_menu_rankings.sql");
const BOT_DOC_KIND_SQL: &str = include_str!("../../../migrations/0018_bot_doc_kind.sql");
const GROUP_CHAT_TYPE_SQL: &str = include_str!("../../../migrations/0019_group_chat_type.sql");
const HOT_TAXONOMY_SQL: &str = include_str!("../../../migrations/0020_hot_taxonomy.sql");
const RANKING_ENTRIES_SQL: &str = include_str!("../../../migrations/0021_ranking_entries.sql");
const SUBMISSION_REVIEWS_SQL: &str = include_str!("../../../migrations/0022_submission_reviews.sql");
const PEER_OPS_SQL: &str = include_str!("../../../migrations/0023_peer_ops.sql");
const PEER_HOT_CATEGORY_SQL: &str = include_str!("../../../migrations/0024_peer_hot_category.sql");
const SUBMISSION_OBSERVATION_SQL: &str = include_str!("../../../migrations/0025_submission_observation.sql");
const GROUP_CAPABILITIES_SQL: &str = include_str!("../../../migrations/0026_group_capabilities.sql");
const HOT_RANK_CONTRACT_SQL: &str = include_str!("../../../migrations/0027_hot_rank_contract.sql");
const RESOURCE_TIERS_SQL: &str = include_str!("../../../migrations/0028_resource_tiers.sql");
const CRAWLER_ACCOUNT_ROLES_SQL: &str = include_str!("../../../migrations/0029_crawler_account_roles.sql");
const COLLECTION_ORCHESTRATION_SQL: &str = include_str!("../../../migrations/0030_collection_orchestration.sql");
const TASK_QUEUE_AND_GROUP_JOBS_SQL: &str = include_str!("../../../migrations/0031_task_queue_and_group_jobs.sql");
const OPS_VIEW_CONTRACT_SQL: &str = include_str!("../../../migrations/0032_ops_view_contract.sql");
const RISK_CENTER_SQL: &str = include_str!("../../../migrations/0033_risk_center.sql");
const BOT_MENU_RANK_CLEANUP_SQL: &str = include_str!("../../../migrations/0034_bot_menu_rank_cleanup.sql");
const MENU_TREE_SQL: &str = include_str!("../../../migrations/0035_menu_tree.sql");
const BRAND_VARIABLES_SQL: &str = include_str!("../../../migrations/0036_brand_variables.sql");
const BOT_MENU_SOSO_ALIGNMENT_SQL: &str = include_str!("../../../migrations/0037_bot_menu_soso_alignment.sql");
const SUB_BOT_INSTANCES_SQL: &str = include_str!("../../../migrations/0038_sub_bot_instances.sql");
const BOT_CLONE_MENU_SQL: &str = include_str!("../../../migrations/0039_bot_clone_menu.sql");
const EARNING_ENGINE_SQL: &str = include_str!("../../../migrations/0040_earning_engine.sql");
const AD_SLOTS_ORDERS_SQL: &str = include_str!("../../../migrations/0041_ad_slots_orders.sql");
const AD_ORDER_PENDING_PAYMENT_SQL: &str = include_str!("../../../migrations/0042_ad_order_pending_payment.sql");
const AD_KEYWORD_RANK_SQL: &str = include_str!("../../../migrations/0043_ad_keyword_rank.sql");
const KEYWORD_TRAFFIC_SQL: &str = include_str!("../../../migrations/0044_keyword_traffic.sql");
const TRAFFIC_UNIFIED_SQL: &str = include_str!("../../../migrations/0045_traffic_unified.sql");
const CLONE_BOT_HOME_MENU_SQL: &str = include_str!("../../../migrations/0046_clone_bot_home_menu.sql");
const ADMISSION_REVIEW_SQL: &str = include_str!("../../../migrations/0047_admission_review.sql");
const VISIBILITY_STATUS_SQL: &str = include_str!("../../../migrations/0048_visibility_status.sql");
const CRAWL_CHECKPOINT_LEASE_SQL: &str = include_str!("../../../migrations/0049_crawl_checkpoint_lease.sql");
const USER_PREFERENCES_SESSIONS_SQL: &str = include_str!("../../../migrations/0050_user_preferences_sessions.sql");
const NOTIFICATION_PREFERENCES_SQL: &str = include_str!("../../../migrations/0057_notification_preferences.sql");
const ANNOTATIONS_SQL: &str = include_str!("../../../migrations/0051_annotations.sql");
const SUBJECT_COLLECTOR_SQL: &str = include_str!("../../../migrations/0052_subject_collector.sql");
const PUBLISH_LOCK_SQL: &str = include_str!("../../../migrations/0053_publish_lock.sql");
const DISCOVERY_ADAPTER_SQL: &str = include_str!("../../../migrations/0054_discovery_adapter.sql");
const RATE_LIMIT_BUDGET_SQL: &str = include_str!("../../../migrations/0055_rate_limit_budget.sql");
const SHARED_INDEX_CATALOG_SQL: &str = include_str!("../../../migrations/0056_shared_index_catalog.sql");
const ADAPTER_HEALTH_SQL: &str = include_str!("../../../migrations/0058_adapter_health.sql");
const CRAWL_INCREMENTAL_SYNC_SQL: &str = include_str!("../../../migrations/0059_crawl_incremental_sync.sql");
const RETIRE_PAGE_MENU_KIND_SQL: &str = include_str!("../../../migrations/0060_retire_page_menu_kind.sql");
const BOT_MENUS_SQL: &str = include_str!("../../../migrations/0061_bot_menus.sql");
const DROP_LEGACY_MENU_SQL: &str = include_str!("../../../migrations/0062_drop_legacy_menu.sql");
const DROP_LEGACY_START_HINT_SQL: &str = include_str!("../../../migrations/0063_drop_legacy_start_hint.sql");
const PAYMENT_OPEN_ORDER_UNIQUE_SQL: &str =
    include_str!("../../../migrations/0064_payment_open_order_unique.sql");
const KEYWORD_TITLE_CASE_UNIQUE_SQL: &str =
    include_str!("../../../migrations/0065_keyword_title_case_unique.sql");
const MENU_BRAND_SQL: &str = include_str!("../../../migrations/0066_menu_brand.sql");

const GROUP_EVENT_DAILY_INDEX_SQL: &str =
    include_str!("../../../migrations/0067_group_event_daily_index.sql");

const DOCUMENT_REACTIONS_SQL: &str = include_str!("../../../migrations/0068_document_reactions.sql");

/// Columns of `ad_campaigns` as `AdCampaign` expects them; `spent_today_cents` reads as 0
/// once the stored spend day is in the past. 自然日口径是北京时间（UTC+8），不是 DB 时区的
/// `CURRENT_DATE`（见 docs/earning-contract.md:18）。
/// A macro so queries can be assembled with `concat!` into `&'static str`.
macro_rules! ad_columns {
    () => {
        "id, owner_tg_uid, advertiser, placement, keywords, match_mode, title, target_url, \
         is_nsfw, bid_cpm_cents, daily_budget_cents, \
         CASE WHEN spent_day = (NOW() AT TIME ZONE 'Asia/Shanghai')::date THEN spent_today_cents ELSE 0 END AS spent_today_cents, \
         impressions, clicks, audit_status, is_active, total_spent_cents, review_note, prepaid, order_id"
    };
}

fn db_err(e: sqlx::Error) -> SousouError {
    SousouError::Storage(e.to_string())
}

/// 0066 §9.4：`menus.brand_name` 撞唯一 → 固定文本 `duplicate brand_name`
/// （后台据此映射 400「品牌名已存在」）。判定走 PG 的错误文本：
/// `duplicate key value violates unique constraint "menus_brand_name_key"` /
/// `... already exists`（只按文本判定，不依赖 sqlx 的 `DatabaseError::code` API）。
fn menu_write_err(e: sqlx::Error) -> SousouError {
    let text = e.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("duplicate key") || lower.contains("unique") || lower.contains("already exists") {
        return SousouError::Storage("duplicate brand_name".into());
    }
    SousouError::Storage(text)
}

async fn load_ingest_metrics_for_update(conn: &mut sqlx::PgConnection) -> Result<IngestMetrics> {
    sqlx::query(
        "INSERT INTO app_settings (key, value) VALUES ($1, '{}'::jsonb) ON CONFLICT (key) DO NOTHING",
    )
    .bind(INGEST_METRICS_SETTING_KEY)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let row = sqlx::query("SELECT value FROM app_settings WHERE key = $1 FOR UPDATE")
        .bind(INGEST_METRICS_SETTING_KEY)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
    let value: serde_json::Value = row.get("value");
    Ok(serde_json::from_value::<IngestMetrics>(value).unwrap_or_default())
}

async fn save_ingest_metrics(conn: &mut sqlx::PgConnection, metrics: &IngestMetrics) -> Result<()> {
    let value = serde_json::to_value(metrics)
        .map_err(|e| SousouError::Storage(format!("serialize ingest metrics failed: {e}")))?;
    sqlx::query("UPDATE app_settings SET value = $2, updated_at = NOW() WHERE key = $1")
        .bind(INGEST_METRICS_SETTING_KEY)
        .bind(value)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

fn ad_slot_db_err(e: sqlx::Error) -> SousouError {
    if e.as_database_error()
        .is_some_and(|d| d.is_unique_violation())
    {
        SousouError::Config("ad_slot: slot_key 已存在".into())
    } else {
        db_err(e)
    }
}

/// `VERTICAL_PROFILE@1` written on every indexed document (R-14). Storage has no
/// algo dependency, so the env var (the same source `AppConfig` reads) is the bridge.
fn row_to_category(r: &sqlx::postgres::PgRow) -> Category {
    Category {
        id: r.get("id"),
        slug: r.get("slug"),
        name: r.get("name"),
        parent_id: r.get("parent_id"),
        vertical: r.get("vertical"),
        sort: r.get("sort"),
        enabled: r.get("enabled"),
    }
}

fn row_to_hot_category(r: &sqlx::postgres::PgRow) -> HotCategory {
    let keywords: serde_json::Value = r.get("keywords");
    HotCategory {
        id: r.get("id"),
        slug: r.get("slug"),
        emoji: r.get("emoji"),
        name: r.get("name"),
        keywords: keywords
            .as_array()
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default(),
        sort: r.get("sort"),
        enabled: r.get("enabled"),
    }
}

fn row_to_hot_keyword_meta(r: &sqlx::postgres::PgRow) -> HotKeywordMeta {
    HotKeywordMeta {
        keyword: r.get("keyword"),
        category_id: r.get("category_id"),
        enabled: r.get("enabled"),
        sort: r.get("sort"),
    }
}

fn row_to_bot_instance(r: &sqlx::postgres::PgRow) -> BotInstance {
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

fn row_to_menu_revision(r: &sqlx::postgres::PgRow) -> MenuRevision {
    MenuRevision {
        id: r.get("id"),
        menu_id: r.get("menu_id"),
        version_no: r.get("version_no"),
        doc: r.try_get("doc").unwrap_or_else(|_| serde_json::json!({})),
        created_at: r.try_get("created_at").unwrap_or_else(|_| Utc::now()),
        updated_at: r.try_get("updated_at").unwrap_or_else(|_| Utc::now()),
        published_at: r.try_get("published_at").ok().flatten(),
        published_by: r.try_get("published_by").ok().flatten(),
        note: r.try_get("note").unwrap_or_default(),
    }
}

/// `menus` 行 → `Menu`。`published_revision_no` / `published_doc` 只有走
/// `LEFT JOIN menu_revisions` 的查询才有列（纯 `RETURNING *` 没有），用 `try_get` 兜底。
fn row_to_menu(r: &sqlx::postgres::PgRow) -> Menu {
    Menu {
        id: r.get("id"),
        brand_name: r.try_get("brand_name").unwrap_or_default(),
        official_channel: r.try_get("official_channel").unwrap_or_default(),
        menu_button: r.try_get("menu_button").unwrap_or_default(),
        draft_doc: r.try_get("draft_doc").unwrap_or_else(|_| serde_json::json!({})),
        published_revision_id: r.try_get("published_revision_id").ok().flatten(),
        published_revision_no: r.try_get("published_revision_no").ok().flatten(),
        published_doc: r.try_get("published_doc").ok().flatten(),
        created_at: r.try_get("created_at").unwrap_or_else(|_| Utc::now()),
        updated_by: r.try_get("updated_by").ok().flatten(),
        updated_at: r.try_get("updated_at").unwrap_or_else(|_| Utc::now()),
    }
}

fn row_to_facet(r: &sqlx::postgres::PgRow) -> Facet {
    Facet {
        id: r.get("id"),
        vertical: r.get("vertical"),
        key: r.get("key"),
        code: r.get("code"),
        label: r.get("label"),
        sort: r.get("sort"),
        enabled: r.get("enabled"),
    }
}

fn row_to_quick_filter(r: &sqlx::postgres::PgRow) -> QuickFilter {
    QuickFilter {
        id: r.get("id"),
        vertical: r.get("vertical"),
        facet_key: r.get("facet_key"),
        code: r.get("code"),
        label: r.get("label"),
        sort: r.get("sort"),
        enabled: r.get("enabled"),
    }
}

fn row_to_keyword(r: &sqlx::postgres::PgRow) -> Keyword {
    Keyword {
        id: r.get("id"),
        title: r.get("title"),
        money_cents: r.get("money_cents"),
        sea: r.get("sea"),
        enabled: r.get("enabled"),
    }
}

fn row_to_keyword_target(r: &sqlx::postgres::PgRow) -> KeywordTarget {
    KeywordTarget {
        id: r.get("id"),
        keyword_id: r.get("keyword_id"),
        peer_id: r.get("peer_id"),
        sort: r.get("sort"),
        paid_until: r.get("paid_until"),
    }
}

fn row_to_discovery_link(r: &sqlx::postgres::PgRow) -> DiscoveryLink {
    DiscoveryLink {
        id: r.get("id"),
        keyword: r.get("keyword"),
        source: CrawlSource::from_code(&r.get::<String, _>("source")),
        provider: r.try_get("provider").unwrap_or_default(),
        username: r.get("username"),
        title: r.get("title"),
        member_count: r.get("member_count"),
        kind: r.get("kind"),
        harvest_state: r.get("harvest_state"),
        discovered_at: r.get("discovered_at"),
    }
}

fn row_to_crawl_meta(value: serde_json::Value) -> CrawlMeta {
    serde_json::from_value(value).unwrap_or_default()
}

fn row_to_rate_limit_budget(r: &sqlx::postgres::PgRow) -> RateLimitBudget {
    RateLimitBudget {
        key: r.get("key"),
        owner: r.try_get("owner").ok().flatten(),
        lease_until: r.try_get("lease_until").ok().flatten(),
        status: r.try_get("status").unwrap_or_else(|_| "healthy".to_string()),
        cooldown_until: r.try_get("cooldown_until").ok().flatten(),
        flood_wait_until: r.try_get("flood_wait_until").ok().flatten(),
        window_day: r.try_get("window_day").ok().flatten(),
        window_count: r.try_get::<i32, _>("window_count").unwrap_or(0),
        last_used_at: r.try_get("last_used_at").ok().flatten(),
        updated_at: r.try_get("updated_at").ok().flatten(),
    }
}



fn row_to_adapter_health(r: &sqlx::postgres::PgRow) -> AdapterHealth {
    let state: String = r.try_get("state").unwrap_or_default();
    AdapterHealth {
        adapter_key: r.get("adapter_key"),
        state: AdapterHealthState::from_code(&state).unwrap_or(AdapterHealthState::Healthy),
        consecutive_failures: r
            .try_get::<i32, _>("consecutive_failures")
            .unwrap_or(0)
            .max(0) as u32,
        total_successes: r.try_get::<i64, _>("total_successes").unwrap_or(0).max(0) as u64,
        total_failures: r.try_get::<i64, _>("total_failures").unwrap_or(0).max(0) as u64,
        last_error: r.try_get("last_error").unwrap_or_default(),
        last_success_at: r.try_get("last_success_at").ok().flatten(),
        last_failure_at: r.try_get("last_failure_at").ok().flatten(),
        circuit_open_until: r.try_get("circuit_open_until").ok().flatten(),
        probe_until: r.try_get("probe_until").ok().flatten(),
        probe_owner: r.try_get("probe_owner").unwrap_or_default(),
        last_node: r.try_get("last_node").unwrap_or_default(),
        version: r.try_get("version").unwrap_or(0),
        updated_at: r.try_get("updated_at").ok().flatten(),
    }
}

fn row_to_crawl_sync_change(r: &sqlx::postgres::PgRow) -> CrawlSyncChange {
    let kind: String = r.try_get("kind").unwrap_or_default();
    CrawlSyncChange {
        id: r.get("id"),
        subject_key: r.get("subject_key"),
        doc_id: r.get("doc_id"),
        message_id: r.try_get("message_id").ok().flatten(),
        kind: CrawlSyncChangeKind::from_code(&kind).unwrap_or(CrawlSyncChangeKind::Delete),
        payload: r.try_get("payload").ok().flatten(),
        dedupe_key: r.get("dedupe_key"),
        created_at: r.try_get("created_at").ok().flatten(),
        applied_at: r.try_get("applied_at").ok().flatten(),
    }
}

async fn save_adapter_health(
    conn: &mut sqlx::PgConnection,
    health: &AdapterHealth,
) -> Result<()> {
    sqlx::query(
        "UPDATE adapter_health SET state = $2, consecutive_failures = $3, total_successes = $4, \
         total_failures = $5, last_error = $6, last_success_at = $7, last_failure_at = $8, \
         circuit_open_until = $9, probe_until = $10, probe_owner = $11, last_node = $12, \
         version = $13, updated_at = COALESCE($14, NOW()) WHERE adapter_key = $1",
    )
    .bind(&health.adapter_key)
    .bind(health.state.as_str())
    .bind(health.consecutive_failures as i32)
    .bind(health.total_successes as i64)
    .bind(health.total_failures as i64)
    .bind(&health.last_error)
    .bind(health.last_success_at)
    .bind(health.last_failure_at)
    .bind(health.circuit_open_until)
    .bind(health.probe_until)
    .bind(&health.probe_owner)
    .bind(&health.last_node)
    .bind(health.version)
    .bind(health.updated_at)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

fn row_to_collector_node(r: &sqlx::postgres::PgRow) -> CollectorNode {
    CollectorNode {
        node_id: r.get("node_id"),
        capabilities: r.get("capabilities"),
        last_heartbeat: r.get("last_heartbeat"),
    }
}

fn row_to_ranking_def(r: &sqlx::postgres::PgRow) -> RankingDef {
    RankingDef {
        key: r.get("key"),
        title: r.get("title"),
        metric: r.get("metric"),
        filter: r.get("filter"),
        limit_n: r.get("limit_n"),
        enabled: r.get("enabled"),
    }
}

fn row_to_ranking_entry(r: &sqlx::postgres::PgRow) -> RankingEntry {
    RankingEntry {
        id: r.get("id"),
        def_key: r.get("def_key"),
        target: r.get("target"),
        title: r.get("title"),
        kind: r.get("kind"),
        sort: r.get("sort"),
        pinned: r.get("pinned"),
        hidden: r.get("hidden"),
        score: r.get("score"),
        meta: r.get("meta"),
    }
}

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
fn row_to_user_ban(r: &sqlx::postgres::PgRow) -> UserBan {
    UserBan {
        tg_user_id: r.get("tg_user_id"),
        active: r.get("active"),
        reason: r.try_get("reason").unwrap_or_default(),
        banned_by: r.try_get("banned_by").unwrap_or_default(),
        banned_at: r.try_get("banned_at").ok().flatten(),
        updated_at: r.try_get("updated_at").ok().flatten(),
    }
}

fn row_to_ranking_snapshot(r: &sqlx::postgres::PgRow) -> RankingSnapshot {
    RankingSnapshot {
        rank_key: r.get("rank_key"),
        computed_at: r.get("computed_at"),
        items: r.get("items"),
    }
}

fn active_profile_version() -> String {
    let name = std::env::var("VERTICAL_PROFILE").unwrap_or_else(|_| "video".to_string());
    format!("{}@1", name.trim().to_ascii_lowercase())
}

/// Escapes LIKE/ILIKE wildcards in user-supplied search text.
fn escape_like(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

pub struct PostgresRedisStorage {
    pg: PgPool,
    redis: ConnectionManager,
}

impl PostgresRedisStorage {
    /// 默认连接池上限（P-9：保留 `connect` 两参签名，测试与旧调用点不受影响）。
    pub const DEFAULT_MAX_CONNECTIONS: u32 = 16;

    /// 与 `AppConfig::database_max_connections` 同一 env / 同一 clamp 规则；
    /// `connect_or_fallback` 走两参 `connect` 时也能生效。
    fn pool_size_from_env() -> u32 {
        std::env::var("DATABASE_MAX_CONNECTIONS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map(|v| v.clamp(1, 200))
            .unwrap_or(Self::DEFAULT_MAX_CONNECTIONS)
    }

    pub async fn connect(database_url: &str, redis_url: &str) -> Result<Self> {
        Self::connect_with_pool_size(database_url, redis_url, Self::pool_size_from_env()).await
    }

    /// P-9：可配置连接池上限（`AppConfig::database_max_connections`，见 `DATABASE_MAX_CONNECTIONS`）。
    pub async fn connect_with_pool_size(
        database_url: &str,
        redis_url: &str,
        max_connections: u32,
    ) -> Result<Self> {
        let pg = PgPoolOptions::new()
            .max_connections(max_connections.clamp(1, 200))
            .acquire_timeout(Duration::from_secs(4))
            .connect(database_url)
            .await
            .map_err(|e| SousouError::Storage(format!("postgres connect failed: {e}")))?;

        Self::run_migrations(&pg).await?;

        let client = redis::Client::open(redis_url)
            .map_err(|e| SousouError::Storage(format!("redis url invalid: {e}")))?;
        let redis = ConnectionManager::new(client)
            .await
            .map_err(|e| SousouError::Storage(format!("redis connect failed: {e}")))?;

        Ok(Self { pg, redis })
    }

    /// Applies each schema script once, in order, recorded in `schema_migrations`.
    ///
    /// Runs under a session advisory lock so instances booting together do not race
    /// inside Postgres' catalog, and skips already-applied versions so a normal boot
    /// takes no DDL locks on live tables. Scripts are idempotent, so databases created
    /// before version tracking existed simply re-apply 0001 once and record it.
    async fn run_migrations(pg: &PgPool) -> Result<()> {
        const MIGRATION_LOCK_KEY: i64 = 0x5050_7350_0001;
        const MIGRATIONS: &[(&str, &str)] = &[
            ("0001_init", INIT_SQL),
            ("0002_admin_console", ADMIN_CONSOLE_SQL),
            ("0003_peer_reviews", PEER_REVIEWS_SQL),
            ("0004_peer_title_index", PEER_TITLE_INDEX_SQL),
            ("0005_doc_simhash_index", DOC_SIMHASH_INDEX_SQL),
            ("0006_peer_quality", PEER_QUALITY_SQL),
            ("0007_payment_orders", PAYMENT_ORDERS_SQL),
            ("0008_generalize", GENERALIZE_SQL),
            ("0009_dimensions", DIMENSIONS_SQL),
            ("0010_branches", BRANCHES_SQL),
            ("0011_keywords", KEYWORDS_SQL),
            ("0012_group_modules", GROUP_MODULES_SQL),
            ("0013_search_logs_fields", SEARCH_LOG_FIELDS_SQL),
            ("0014_kind_facets", KIND_FACETS_SQL),
            ("0015_discovery_links", DISCOVERY_LINKS_SQL),
            ("0016_federation_nodes", FEDERATION_NODES_SQL),
            ("0017_menu_rankings", MENU_RANKINGS_SQL),
            ("0018_bot_doc_kind", BOT_DOC_KIND_SQL),
            ("0019_group_chat_type", GROUP_CHAT_TYPE_SQL),
            ("0020_hot_taxonomy", HOT_TAXONOMY_SQL),
            ("0021_ranking_entries", RANKING_ENTRIES_SQL),
            ("0022_submission_reviews", SUBMISSION_REVIEWS_SQL),
            ("0023_peer_ops", PEER_OPS_SQL),
            ("0024_peer_hot_category", PEER_HOT_CATEGORY_SQL),
            ("0025_submission_observation", SUBMISSION_OBSERVATION_SQL),
            ("0026_group_capabilities", GROUP_CAPABILITIES_SQL),
            ("0027_hot_rank_contract", HOT_RANK_CONTRACT_SQL),
            ("0028_resource_tiers", RESOURCE_TIERS_SQL),
            ("0029_crawler_account_roles", CRAWLER_ACCOUNT_ROLES_SQL),
            ("0030_collection_orchestration", COLLECTION_ORCHESTRATION_SQL),
            ("0031_task_queue_and_group_jobs", TASK_QUEUE_AND_GROUP_JOBS_SQL),
            ("0032_ops_view_contract", OPS_VIEW_CONTRACT_SQL),
            ("0033_risk_center", RISK_CENTER_SQL),
            ("0034_bot_menu_rank_cleanup", BOT_MENU_RANK_CLEANUP_SQL),
            ("0035_menu_tree", MENU_TREE_SQL),
            ("0036_brand_variables", BRAND_VARIABLES_SQL),
            ("0037_bot_menu_soso_alignment", BOT_MENU_SOSO_ALIGNMENT_SQL),
            ("0038_sub_bot_instances", SUB_BOT_INSTANCES_SQL),
            ("0039_bot_clone_menu", BOT_CLONE_MENU_SQL),
            ("0040_earning_engine", EARNING_ENGINE_SQL),
            ("0041_ad_slots_orders", AD_SLOTS_ORDERS_SQL),
            ("0042_ad_order_pending_payment", AD_ORDER_PENDING_PAYMENT_SQL),
            ("0043_ad_keyword_rank", AD_KEYWORD_RANK_SQL),
            ("0044_keyword_traffic", KEYWORD_TRAFFIC_SQL),
            ("0045_traffic_unified", TRAFFIC_UNIFIED_SQL),
            ("0046_clone_bot_home_menu", CLONE_BOT_HOME_MENU_SQL),
            ("0047_admission_review", ADMISSION_REVIEW_SQL),
            ("0048_visibility_status", VISIBILITY_STATUS_SQL),
            ("0049_crawl_checkpoint_lease", CRAWL_CHECKPOINT_LEASE_SQL),
            ("0050_user_preferences_sessions", USER_PREFERENCES_SESSIONS_SQL),
            ("0051_annotations", ANNOTATIONS_SQL),
            ("0052_subject_collector", SUBJECT_COLLECTOR_SQL),
            ("0053_publish_lock", PUBLISH_LOCK_SQL),
            ("0054_discovery_adapter", DISCOVERY_ADAPTER_SQL),
            ("0055_rate_limit_budget", RATE_LIMIT_BUDGET_SQL),
            ("0056_shared_index_catalog", SHARED_INDEX_CATALOG_SQL),
            ("0057_notification_preferences", NOTIFICATION_PREFERENCES_SQL),
            ("0058_adapter_health", ADAPTER_HEALTH_SQL),
            ("0059_crawl_incremental_sync", CRAWL_INCREMENTAL_SYNC_SQL),
            ("0060_retire_page_menu_kind", RETIRE_PAGE_MENU_KIND_SQL),
            ("0061_bot_menus", BOT_MENUS_SQL),
            ("0062_drop_legacy_menu", DROP_LEGACY_MENU_SQL),
            ("0063_drop_legacy_start_hint", DROP_LEGACY_START_HINT_SQL),
            ("0064_payment_open_order_unique", PAYMENT_OPEN_ORDER_UNIQUE_SQL),
            ("0065_keyword_title_case_unique", KEYWORD_TITLE_CASE_UNIQUE_SQL),
            ("0066_menu_brand", MENU_BRAND_SQL),
            ("0067_group_event_daily_index", GROUP_EVENT_DAILY_INDEX_SQL),
            ("0068_document_reactions", DOCUMENT_REACTIONS_SQL),
        ];
        let mig_err = |stage: &str, e: sqlx::Error| SousouError::Storage(format!("migration {stage} failed: {e}"));

        let mut conn = pg.acquire().await.map_err(|e| mig_err("connect", e))?;
        sqlx::query("SELECT pg_advisory_lock($1)")
            .bind(MIGRATION_LOCK_KEY)
            .execute(&mut *conn)
            .await
            .map_err(|e| mig_err("lock", e))?;

        let result = async {
            sqlx::raw_sql(
                "CREATE TABLE IF NOT EXISTS schema_migrations (version TEXT PRIMARY KEY, applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW())",
            )
            .execute(&mut *conn)
            .await
            .map_err(|e| mig_err("bookkeeping", e))?;
            let applied: Vec<String> = sqlx::query_scalar("SELECT version FROM schema_migrations")
                .fetch_all(&mut *conn)
                .await
                .map_err(|e| mig_err("bookkeeping", e))?;

            for (version, sql) in MIGRATIONS {
                if applied.iter().any(|v| v == version) {
                    continue;
                }
                let mut tx = conn.begin().await.map_err(|e| mig_err(version, e))?;
                sqlx::raw_sql(*sql).execute(&mut *tx).await.map_err(|e| mig_err(version, e))?;
                sqlx::query("INSERT INTO schema_migrations (version) VALUES ($1)")
                    .bind(*version)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| mig_err(version, e))?;
                tx.commit().await.map_err(|e| mig_err(version, e))?;
                tracing::info!("Applied schema migration {version}");
            }
            Ok::<(), SousouError>(())
        }
        .await;

        let _ = sqlx::query("SELECT pg_advisory_unlock($1)")
            .bind(MIGRATION_LOCK_KEY)
            .execute(&mut *conn)
            .await;
        result
    }

    fn row_to_search_task(r: &sqlx::postgres::PgRow) -> SearchTask {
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

    fn row_to_search_task_event(r: &sqlx::postgres::PgRow) -> SearchTaskEvent {
        SearchTaskEvent {
            id: r.get("id"),
            task_id: r.get("task_id"),
            kind: r.get("kind"),
            payload: r.try_get("payload").unwrap_or_else(|_| serde_json::json!({})),
            created_at: r.try_get("created_at").ok().flatten(),
        }
    }

    fn row_to_traffic_token(r: &sqlx::postgres::PgRow) -> TrafficToken {
        TrafficToken {
            token: r.get("token"),
            purpose: r.get("purpose"),
            creator_tg_uid: r.try_get("creator_tg_uid").unwrap_or(0),
            bot_id: r.try_get("bot_id").unwrap_or(0),
            bot_username: r.try_get("bot_username").unwrap_or_default(),
            entry_kind: r.try_get("entry_kind").unwrap_or_default(),
            search_task_id: r.try_get("search_task_id").ok().flatten(),
            order_id: r.try_get("order_id").ok().flatten(),
            campaign_id: r.try_get("campaign_id").ok().flatten(),
            source_chat_id: r.try_get("source_chat_id").ok().flatten(),
            target_kind: r.try_get("target_kind").unwrap_or_default(),
            target_ref: r.try_get("target_ref").unwrap_or_default(),
            target_url: r.try_get("target_url").unwrap_or_default(),
            meta: r.try_get("meta").unwrap_or_else(|_| serde_json::json!({})),
            expires_at: r.try_get("expires_at").ok().flatten(),
            single_use: r.try_get("single_use").unwrap_or(false),
            used_at: r.try_get("used_at").ok().flatten(),
            created_at: r.try_get("created_at").ok().flatten(),
        }
    }

    fn row_to_traffic_event(r: &sqlx::postgres::PgRow) -> TrafficEvent {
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

    fn row_to_bot_job(r: &sqlx::postgres::PgRow) -> BotJob {
        BotJob {
            id: r.get("id"),
            bot_username: r.try_get("bot_username").unwrap_or_default(),
            chat_id: r.try_get("chat_id").unwrap_or(0),
            job_kind: r.get("job_kind"),
            dedupe_key: r.try_get("dedupe_key").ok().flatten(),
            search_task_id: r.try_get("search_task_id").ok().flatten(),
            payload: r.try_get("payload").unwrap_or_else(|_| serde_json::json!({})),
            run_at: r.get("run_at"),
            state: r.get("state"),
            attempts: r.try_get("attempts").unwrap_or(0),
            lease_owner: r.try_get("lease_owner").ok().flatten(),
            lease_until: r.try_get("lease_until").ok().flatten(),
            last_error: r.try_get("last_error").unwrap_or_default(),
            created_at: r.try_get("created_at").ok().flatten(),
            updated_at: r.try_get("updated_at").ok().flatten(),
            finished_at: r.try_get("finished_at").ok().flatten(),
        }
    }

    fn row_to_peer(row: &sqlx::postgres::PgRow) -> TgPeer {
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

    fn row_to_ad(r: &sqlx::postgres::PgRow) -> AdCampaign {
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

    fn row_to_ad_slot(r: &sqlx::postgres::PgRow) -> AdSlot {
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

    fn row_to_ad_order(r: &sqlx::postgres::PgRow) -> AdOrder {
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

    fn row_to_wallet(r: &sqlx::postgres::PgRow) -> WalletAccount {
        WalletAccount {
            tg_user_id: r.get("tg_user_id"),
            ad_balance_cents: r.get("ad_balance_cents"),
            earning_balance_cents: r.get("earning_balance_cents"),
            total_recharged_cents: r.get("total_recharged_cents"),
            total_earned_cents: r.get("total_earned_cents"),
        }
    }

    fn row_to_withdrawal(r: &sqlx::postgres::PgRow) -> WithdrawalRequest {
        WithdrawalRequest {
            id: r.get("id"),
            tg_user_id: r.get("tg_user_id"),
            amount_cents: r.get("amount_cents"),
            chain: r.get("chain"),
            address: r.get("address"),
            status: r.get("status"),
            payout_tx_hash: r.get("payout_tx_hash"),
            reject_reason: r.get("reject_reason"),
            created_at: r.get("created_at"),
            processed_at: r.get("processed_at"),
        }
    }

    fn row_to_payment_order(r: &sqlx::postgres::PgRow) -> PaymentOrder {
        PaymentOrder {
            order_id: r.get("order_id"),
            tg_user_id: r.get("tg_user_id"),
            provider: r.get("provider"),
            amount_cents: r.get("amount_cents"),
            fiat_currency: r.get("fiat_currency"),
            fiat_amount: r.get("fiat_amount"),
            token: r.get("token"),
            network: r.get("network"),
            trade_id: r.get("trade_id"),
            payment_url: r.get("payment_url"),
            receive_address: r.get("receive_address"),
            block_transaction_id: r.get("block_transaction_id"),
            status: r.get("status"),
            paid_cents: r.get("paid_cents"),
            error: r.get("error"),
            raw_create: r.get("raw_create"),
            raw_callback: r.get("raw_callback"),
            created_at: r.get("created_at"),
            expires_at: r.get("expires_at"),
            paid_at: r.get("paid_at"),
        }
    }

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

    /// Inserts a ledger row. Returns false when `tx_id` already exists (idempotent replay).
    async fn insert_ledger(
        conn: &mut sqlx::PgConnection,
        tx_id: &str,
        tg_user_id: i64,
        tx_kind: &str,
        balance: BalanceKind,
        amount_cents: i64,
        memo: &str,
    ) -> Result<bool> {
        Self::insert_ledger_src(conn, tx_id, tg_user_id, tx_kind, balance, amount_cents, memo, "", None).await
    }

    /// Inserts a ledger row with a source reference (group/bot/invitee/task key).
    #[allow(clippy::too_many_arguments)]
    async fn insert_ledger_src(
        conn: &mut sqlx::PgConnection,
        tx_id: &str,
        tg_user_id: i64,
        tx_kind: &str,
        balance: BalanceKind,
        amount_cents: i64,
        memo: &str,
        source_ref: &str,
        earning_day: Option<NaiveDate>,
    ) -> Result<bool> {
        let res = sqlx::query(
            "INSERT INTO wallet_transactions (tx_id, tg_user_id, tx_kind, amount_cents, balance_kind, memo, source_ref, earning_day) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (tx_id) DO NOTHING",
        )
        .bind(tx_id)
        .bind(tg_user_id)
        .bind(tx_kind)
        .bind(amount_cents)
        .bind(balance.as_str())
        .bind(memo)
        .bind(source_ref)
        .bind(earning_day)
        .execute(conn)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    /// Refunds a prepaid ad order to the owner's ad wallet (idempotent on tx_id).
    async fn refund_ad_order_wallet(conn: &mut sqlx::PgConnection, order: &AdOrder) -> Result<bool> {
        if order.price_cents <= 0 {
            return Ok(false);
        }
        Self::lock_wallet(conn, order.owner_tg_uid).await?;
        let fresh = Self::insert_ledger(
            conn,
            &format!("adorder:{}:refund", order.id),
            order.owner_tg_uid,
            "ad_refund",
            BalanceKind::Ad,
            order.price_cents,
            &format!("广告订单 #{} 退款", order.id),
        )
        .await?;
        if fresh {
            sqlx::query(
                "UPDATE wallets SET ad_balance_cents = ad_balance_cents + $2, updated_at = NOW() WHERE tg_user_id = $1",
            )
            .bind(order.owner_tg_uid)
            .bind(order.price_cents)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        }
        Ok(fresh)
    }

    /// Ensures a wallet row exists and locks it for the rest of the transaction.
    async fn lock_wallet(conn: &mut sqlx::PgConnection, tg_user_id: i64) -> Result<WalletAccount> {
        sqlx::query("INSERT INTO wallets (tg_user_id) VALUES ($1) ON CONFLICT (tg_user_id) DO NOTHING")
            .bind(tg_user_id)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM wallets WHERE tg_user_id = $1 FOR UPDATE")
            .bind(tg_user_id)
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
        Ok(Self::row_to_wallet(&row))
    }

    fn row_to_doc(row: &sqlx::postgres::PgRow) -> IndexedDocument {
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

#[async_trait]
impl StorageRepository for PostgresRedisStorage {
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

    async fn enqueue_crawl_task(&self, task: CrawlTask) -> Result<bool> {
        // 排队中/处理中不重复入队；已结束（indexed/failed/rejected）的目标可重新入队，
        // 例如人工通过后把浅采任务升级为 full 全量采集。
        let res = sqlx::query(
            r#"
            INSERT INTO crawl_submissions (raw_target, source, submitted_by_tg_uid, priority, state, stage, meta)
            VALUES ($1, $2, $3, $4, 'queued', $5, $6)
            ON CONFLICT (raw_target) DO UPDATE SET
                source = EXCLUDED.source,
                submitted_by_tg_uid = EXCLUDED.submitted_by_tg_uid,
                priority = EXCLUDED.priority,
                stage = EXCLUDED.stage,
                meta = EXCLUDED.meta,
                state = 'queued',
                reject_reason = NULL,
                processed_at = NULL,
                lease_until = NULL,
                owner_node = NULL,
                attempts = 0
            WHERE crawl_submissions.state NOT IN ('queued', 'processing')
            "#,
        )
        .bind(&task.target)
        .bind(task.source.code())
        .bind(task.submitted_by)
        .bind(task.priority)
        .bind(&task.stage)
        .bind(serde_json::to_value(&task.meta).unwrap_or_else(|_| serde_json::json!({})))
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(res.rows_affected() > 0)
    }

    async fn get_crawl_checkpoint(&self, subject_key: &str) -> Result<Option<CrawlCheckpoint>> {
        let row = sqlx::query(
            "SELECT subject_key, newest_cursor, oldest_cursor, pending_gaps, updated_at FROM crawl_checkpoints WHERE subject_key = $1",
        )
        .bind(subject_key)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| {
            let pending: serde_json::Value = r.try_get("pending_gaps").unwrap_or_else(|_| serde_json::json!([]));
            CrawlCheckpoint {
                subject_key: r.get("subject_key"),
                newest_cursor: r.get("newest_cursor"),
                oldest_cursor: r.get("oldest_cursor"),
                pending_gaps: serde_json::from_value(pending).unwrap_or_default(),
                updated_at: r.get("updated_at"),
            }
        }))
    }

    async fn upsert_crawl_checkpoint(&self, checkpoint: &CrawlCheckpoint, lease: Option<&TaskLease>) -> Result<bool> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        if let Some(lease) = lease {
            let allowed: Option<i32> = sqlx::query_scalar(
                "SELECT 1 FROM crawl_submissions WHERE id = $1 AND owner_node = $2 AND state = 'processing' \
                 AND attempts = $3 AND (lease_until IS NULL OR lease_until >= NOW())",
            )
            .bind(lease.task_id)
            .bind(&lease.owner_node)
            .bind(lease.attempts as i32)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
            if allowed.is_none() {
                return Ok(false);
            }
        }
        let pending = serde_json::to_value(merge_crawl_gaps(&checkpoint.pending_gaps, std::iter::empty()))
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        sqlx::query(
            "INSERT INTO crawl_checkpoints (subject_key, newest_cursor, oldest_cursor, pending_gaps, updated_at) \
             VALUES ($1, $2, $3, $4, NOW()) \
             ON CONFLICT (subject_key) DO UPDATE SET newest_cursor = EXCLUDED.newest_cursor, \
                oldest_cursor = EXCLUDED.oldest_cursor, pending_gaps = EXCLUDED.pending_gaps, updated_at = NOW()",
        )
        .bind(&checkpoint.subject_key)
        .bind(checkpoint.newest_cursor)
        .bind(checkpoint.oldest_cursor)
        .bind(pending)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(true)
    }

    async fn append_crawl_sync_change(&self, change: &CrawlSyncChange) -> Result<CrawlSyncChange> {
        let row = sqlx::query(
            "INSERT INTO crawl_sync_changes (subject_key, doc_id, message_id, kind, payload, dedupe_key) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (dedupe_key) DO UPDATE SET dedupe_key = EXCLUDED.dedupe_key \
             RETURNING id, subject_key, doc_id, message_id, kind, payload, dedupe_key, created_at, applied_at",
        )
        .bind(&change.subject_key)
        .bind(&change.doc_id)
        .bind(change.message_id)
        .bind(change.kind.as_str())
        .bind(change.payload.clone())
        .bind(&change.dedupe_key)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_crawl_sync_change(&row))
    }

    async fn list_pending_crawl_sync_changes(&self, subject_key: &str, limit: usize) -> Result<Vec<CrawlSyncChange>> {
        let rows = sqlx::query(
            "SELECT id, subject_key, doc_id, message_id, kind, payload, dedupe_key, created_at, applied_at \
             FROM crawl_sync_changes WHERE subject_key = $1 AND applied_at IS NULL \
             ORDER BY id ASC LIMIT $2",
        )
        .bind(subject_key)
        .bind(limit.max(1) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_crawl_sync_change).collect())
    }

    async fn list_crawl_sync_deletions(&self, subject_key: &str) -> Result<Vec<CrawlSyncChange>> {
        let rows = sqlx::query(
            "SELECT id, subject_key, doc_id, message_id, kind, payload, dedupe_key, created_at, applied_at \
             FROM crawl_sync_changes WHERE subject_key = $1 AND kind = 'delete' ORDER BY id ASC",
        )
        .bind(subject_key)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_crawl_sync_change).collect())
    }

    async fn mark_crawl_sync_changes_applied(&self, subject_key: &str, ids: &[i64]) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let res = sqlx::query(
            "UPDATE crawl_sync_changes SET applied_at = NOW() \
             WHERE subject_key = $1 AND id = ANY($2) AND applied_at IS NULL",
        )
        .bind(subject_key)
        .bind(ids)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() as usize)
    }

    async fn purge_crawl_sync_changes(&self, older_than_days: i64) -> Result<usize> {
        // 只删「已应用 + 超过 TTL」的行；未应用变更绝不清理（否则事件丢失）。
        let res = sqlx::query(
            "DELETE FROM crawl_sync_changes              WHERE applied_at IS NOT NULL                AND created_at < NOW() - ($1::bigint * INTERVAL '1 day')",
        )
        .bind(older_than_days.max(0))
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() as usize)
    }

    async fn acquire_publish_lock(
        &self,
        lock_key: &str,
        owner: &str,
        ttl_secs: i64,
    ) -> Result<Option<PublishLock>> {
        let row = sqlx::query(
            "INSERT INTO index_publish_locks (lock_key, owner, fence, acquired_at, expires_at) \
             VALUES ($1, $2, 1, NOW(), NOW() + ($3::double precision * INTERVAL '1 second')) \
             ON CONFLICT (lock_key) DO UPDATE SET \
                owner = EXCLUDED.owner, \
                fence = index_publish_locks.fence + 1, \
                acquired_at = NOW(), \
                expires_at = EXCLUDED.expires_at \
             WHERE index_publish_locks.expires_at <= NOW() OR index_publish_locks.owner = EXCLUDED.owner \
             RETURNING lock_key, owner, fence, acquired_at, expires_at",
        )
        .bind(lock_key)
        .bind(owner)
        .bind(ttl_secs.clamp(1, 86_400) as f64)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| PublishLock {
            lock_key: r.get("lock_key"),
            owner: r.get("owner"),
            fence: r.get("fence"),
            acquired_at: r.get("acquired_at"),
            expires_at: r.get("expires_at"),
        }))
    }

    async fn release_publish_lock(&self, lock_key: &str, owner: &str) -> Result<bool> {
        // 不 DELETE 行：保留 fence 序列（fence 必须跨「释放→重新获取」单调递增；
        // 删行会让下一次 acquire 的 INSERT 从 fence=1 重新开始，与 memory 后端
        // 的全局 setTimeout 自增语义不一致）。置 expires_at = NOW() → 行立即失效，
        // get_publish_lock 的 `expires_at > NOW()` 过滤掉它，下一次 acquire 走
        // ON CONFLICT 的 `expires_at <= NOW()` 分支把 fence + 1。
        let result = sqlx::query(
            "UPDATE index_publish_locks SET expires_at = NOW()              WHERE lock_key = $1 AND owner = $2 AND expires_at > NOW()",
        )
        .bind(lock_key)
        .bind(owner)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn get_publish_lock(&self, lock_key: &str) -> Result<Option<PublishLock>> {
        let row = sqlx::query(
            "SELECT lock_key, owner, fence, acquired_at, expires_at \
             FROM index_publish_locks WHERE lock_key = $1 AND expires_at > NOW()",
        )
        .bind(lock_key)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| PublishLock {
            lock_key: r.get("lock_key"),
            owner: r.get("owner"),
            fence: r.get("fence"),
            acquired_at: r.get("acquired_at"),
            expires_at: r.get("expires_at"),
        }))
    }

    async fn begin_publish(&self, run: &PublishRunSummary) -> Result<()> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut metrics = load_ingest_metrics_for_update(&mut tx).await?;
        metrics.record_begin(run);
        save_ingest_metrics(&mut tx, &metrics).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn finalize_publish(
        &self,
        run: &PublishRunSummary,
        checkpoint: Option<&CrawlCheckpoint>,
        samples_ms: &[u64],
        lease: Option<&TaskLease>,
    ) -> Result<IngestMetrics> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        if let Some(lease) = lease {
            let allowed: Option<i32> = sqlx::query_scalar(
                "SELECT 1 FROM crawl_submissions WHERE id = $1 AND owner_node = $2 AND state = 'processing' \
                 AND attempts = $3 AND (lease_until IS NULL OR lease_until >= NOW())",
            )
            .bind(lease.task_id)
            .bind(&lease.owner_node)
            .bind(lease.attempts as i32)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
            if allowed.is_none() {
                return Err(SousouError::Crawler("crawl task lease lost; publish checkpoint rejected".into()));
            }
        }
        if let Some(cp) = checkpoint {
            let pending = serde_json::to_value(merge_crawl_gaps(&cp.pending_gaps, std::iter::empty()))
                .map_err(|e| SousouError::Storage(e.to_string()))?;
            sqlx::query(
                "INSERT INTO crawl_checkpoints (subject_key, newest_cursor, oldest_cursor, pending_gaps, updated_at) \
                 VALUES ($1, $2, $3, $4, NOW()) \
                 ON CONFLICT (subject_key) DO UPDATE SET newest_cursor = EXCLUDED.newest_cursor, \
                    oldest_cursor = EXCLUDED.oldest_cursor, pending_gaps = EXCLUDED.pending_gaps, updated_at = NOW()",
            )
            .bind(&cp.subject_key)
            .bind(cp.newest_cursor)
            .bind(cp.oldest_cursor)
            .bind(pending)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        let mut metrics = load_ingest_metrics_for_update(&mut tx).await?;
        metrics.record_finalize(run, samples_ms);
        save_ingest_metrics(&mut tx, &metrics).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(metrics)
    }
    async fn fail_publish(&self, publish_id: &str, error: &str) -> Result<IngestMetrics> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut metrics = load_ingest_metrics_for_update(&mut tx).await?;
        metrics.record_failure(publish_id, error);
        save_ingest_metrics(&mut tx, &metrics).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(metrics)
    }

    async fn finish_crawl_task(&self, task: &CrawlTask, state: &str, reason: Option<&str>) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO crawl_submissions (raw_target, source, submitted_by_tg_uid, priority, state, reject_reason, processed_at, stage, meta)
            VALUES ($1, $2, $3, $4, $5, $6, NOW(), $7, $8)
            ON CONFLICT (raw_target) DO UPDATE SET
                source = EXCLUDED.source,
                submitted_by_tg_uid = EXCLUDED.submitted_by_tg_uid,
                priority = EXCLUDED.priority,
                state = EXCLUDED.state,
                reject_reason = EXCLUDED.reject_reason,
                processed_at = NOW(),
                stage = EXCLUDED.stage,
                meta = EXCLUDED.meta,
                lease_until = NULL,
                owner_node = NULL
            "#,
        )
        .bind(&task.target)
        .bind(task.source.code())
        .bind(task.submitted_by)
        .bind(task.priority)
        .bind(state)
        .bind(reason.map(|r| r.chars().take(500).collect::<String>()))
        .bind(&task.stage)
        .bind(serde_json::to_value(&task.meta).unwrap_or_else(|_| serde_json::json!({})))
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn requeue_stale_crawls(&self, older_than_hours: i64, limit: usize) -> Result<usize> {
        let rows = sqlx::query(
            r#"
            UPDATE crawl_submissions SET
                state = 'queued',
                reject_reason = NULL,
                stage = CASE WHEN state = 'indexed' THEN 'shallow' ELSE stage END,
                lease_until = NULL,
                owner_node = NULL
            WHERE id IN (
                SELECT id FROM crawl_submissions
                WHERE raw_target LIKE '@%'
                  AND (
                    (state IN ('indexed', 'failed') AND processed_at < NOW() - make_interval(hours => $1::int))
                    OR (state = 'processing' AND lease_until IS NOT NULL AND lease_until < NOW())
                  )
                ORDER BY priority DESC, processed_at ASC
                LIMIT $2
            )
            RETURNING id
            "#,
        )
        .bind(older_than_hours.clamp(0, 24 * 365) as i32)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.len())
    }

    async fn list_submissions(&self, limit: usize) -> Result<Vec<(i64, CrawlTask, String)>> {
        let rows = sqlx::query(
            "SELECT id, raw_target, source, submitted_by_tg_uid, priority, state, stage, meta FROM crawl_submissions ORDER BY id DESC LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| {
                (
                    r.get("id"),
                    CrawlTask {
                        target: r.get("raw_target"),
                        source: CrawlSource::from_code(&r.get::<String, _>("source")),
                        priority: r.get("priority"),
                        submitted_by: r.get("submitted_by_tg_uid"),
                        stage: r.get("stage"),
                        meta: row_to_crawl_meta(r.get("meta")),
                    },
                    r.get("state"),
                )
            })
            .collect())
    }

    async fn list_crawler_accounts(&self) -> Result<Vec<CrawlerAccount>> {
        let rows = sqlx::query("SELECT * FROM crawler_accounts ORDER BY health_score DESC")
            .fetch_all(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| CrawlerAccount {
                id: r.get("id"),
                phone_masked: r.get("phone_masked"),
                session_path: r.get("session_path"),
                proxy_url: r.get("proxy_url"),
                status: r.get("status"),
                flood_wait_until: r.get("flood_wait_until"),
                joined_groups_count: r.get("joined_groups_count"),
                daily_joins: r.get("daily_joins"),
                total_crawled: r.get::<i64, _>("total_crawled") as u64,
                health_score: r.get("health_score"),
                roles: r
                    .try_get::<Vec<String>, _>("roles")
                    .ok()
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(sousou_core::default_crawler_roles),
                cooldown_until: r.try_get("cooldown_until").ok().flatten(),
            })
            .collect())
    }

    async fn upsert_crawler_account(&self, a: &CrawlerAccount) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO crawler_accounts (id, phone_masked, session_path, proxy_url, status, flood_wait_until, joined_groups_count, daily_joins, total_crawled, health_score, roles, cooldown_until, last_used_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,NOW())
            ON CONFLICT (id) DO UPDATE SET
                status = EXCLUDED.status,
                flood_wait_until = EXCLUDED.flood_wait_until,
                joined_groups_count = EXCLUDED.joined_groups_count,
                daily_joins = EXCLUDED.daily_joins,
                total_crawled = EXCLUDED.total_crawled,
                health_score = EXCLUDED.health_score,
                roles = EXCLUDED.roles,
                cooldown_until = EXCLUDED.cooldown_until,
                last_used_at = NOW()
            "#,
        )
        .bind(&a.id)
        .bind(&a.phone_masked)
        .bind(&a.session_path)
        .bind(&a.proxy_url)
        .bind(&a.status)
        .bind(a.flood_wait_until)
        .bind(a.joined_groups_count)
        .bind(a.daily_joins)
        .bind(a.total_crawled as i64)
        .bind(a.health_score)
        .bind(&a.roles)
        .bind(a.cooldown_until)
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(())
    }

    async fn list_rate_limit_budgets(&self) -> Result<Vec<RateLimitBudget>> {
        let rows = sqlx::query("SELECT * FROM rate_limit_budgets ORDER BY key")
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_rate_limit_budget).collect())
    }

    async fn try_claim_rate_limit_budget(
        &self,
        key: &str,
        owner: &str,
        lease_until: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Option<RateLimitBudget>> {
        let row = sqlx::query(
            r#"
            INSERT INTO rate_limit_budgets (key, owner, lease_until, status, updated_at)
            VALUES ($1, $2, $3, 'healthy', $4)
            ON CONFLICT (key) DO UPDATE SET
                status = CASE
                    WHEN rate_limit_budgets.status = 'flood_wait'
                         AND (rate_limit_budgets.flood_wait_until IS NULL OR rate_limit_budgets.flood_wait_until <= $4)
                    THEN 'healthy' ELSE rate_limit_budgets.status END,
                flood_wait_until = CASE
                    WHEN rate_limit_budgets.status = 'flood_wait'
                         AND (rate_limit_budgets.flood_wait_until IS NULL OR rate_limit_budgets.flood_wait_until <= $4)
                    THEN NULL ELSE rate_limit_budgets.flood_wait_until END,
                owner = $2,
                lease_until = $3,
                updated_at = $4
            WHERE (rate_limit_budgets.lease_until IS NULL OR rate_limit_budgets.lease_until <= $4)
              AND (
                  rate_limit_budgets.status NOT IN ('flood_wait', 'banned', 'disabled')
                  OR (rate_limit_budgets.status = 'flood_wait'
                      AND (rate_limit_budgets.flood_wait_until IS NULL OR rate_limit_budgets.flood_wait_until <= $4))
              )
            RETURNING *
            "#,
        )
        .bind(key)
        .bind(owner)
        .bind(lease_until)
        .bind(now)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_rate_limit_budget))
    }

    async fn update_rate_limit_budget_usage(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE rate_limit_budgets \
             SET window_day = $3, window_count = $4, last_used_at = $5, updated_at = NOW() \
             WHERE key = $1 AND owner = $2",
        )
        .bind(&budget.key)
        .bind(expected_owner)
        .bind(budget.window_day)
        .bind(budget.window_count)
        .bind(budget.last_used_at)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn release_rate_limit_budget(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE rate_limit_budgets \
             SET owner = NULL, lease_until = NULL, status = $3, cooldown_until = $4, \
                 flood_wait_until = $5, window_day = $6, window_count = $7, last_used_at = $8, \
                 updated_at = NOW() \
             WHERE key = $1 AND owner = $2",
        )
        .bind(&budget.key)
        .bind(expected_owner)
        .bind(&budget.status)
        .bind(budget.cooldown_until)
        .bind(budget.flood_wait_until)
        .bind(budget.window_day)
        .bind(budget.window_count)
        .bind(budget.last_used_at)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn update_rate_limit_budget_limits(
        &self,
        key: &str,
        status: &str,
        cooldown_until: Option<DateTime<Utc>>,
        flood_wait_until: Option<DateTime<Utc>>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO rate_limit_budgets (key, status, cooldown_until, flood_wait_until) \
             VALUES ($1, $2, $3, $4) \
             ON CONFLICT (key) DO UPDATE SET \
                 status = EXCLUDED.status, cooldown_until = EXCLUDED.cooldown_until, \
                 flood_wait_until = EXCLUDED.flood_wait_until, updated_at = NOW()",
        )
        .bind(key)
        .bind(status)
        .bind(cooldown_until)
        .bind(flood_wait_until)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get_adapter_health(&self, adapter_key: &str) -> Result<Option<AdapterHealth>> {
        let row = sqlx::query("SELECT * FROM adapter_health WHERE adapter_key = $1")
            .bind(adapter_key)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_adapter_health))
    }

    async fn list_adapter_health(&self) -> Result<Vec<AdapterHealth>> {
        let rows = sqlx::query("SELECT * FROM adapter_health ORDER BY adapter_key")
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_adapter_health).collect())
    }

    async fn begin_adapter_call(
        &self,
        adapter_key: &str,
        node_id: &str,
        policy: &AdapterHealthPolicy,
        now: DateTime<Utc>,
    ) -> Result<AdapterCallDecision> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO adapter_health (adapter_key, updated_at) VALUES ($1, $2) \
             ON CONFLICT (adapter_key) DO NOTHING",
        )
        .bind(adapter_key)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM adapter_health WHERE adapter_key = $1 FOR UPDATE")
            .bind(adapter_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        let mut health = row_to_adapter_health(&row);
        let decision = adapter_health_on_begin(&mut health, node_id, policy, now);
        save_adapter_health(&mut tx, &health).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(decision)
    }

    async fn finish_adapter_call(
        &self,
        adapter_key: &str,
        node_id: &str,
        success: bool,
        error: Option<&str>,
        policy: &AdapterHealthPolicy,
        now: DateTime<Utc>,
    ) -> Result<AdapterHealth> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO adapter_health (adapter_key, updated_at) VALUES ($1, $2) \
             ON CONFLICT (adapter_key) DO NOTHING",
        )
        .bind(adapter_key)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM adapter_health WHERE adapter_key = $1 FOR UPDATE")
            .bind(adapter_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        let mut health = row_to_adapter_health(&row);
        adapter_health_on_finish(&mut health, node_id, success, error, policy, now);
        save_adapter_health(&mut tx, &health).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(health)
    }

    async fn reset_adapter_health(
        &self,
        adapter_key: &str,
        node_id: &str,
    ) -> Result<AdapterHealth> {
        let now = Utc::now();
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO adapter_health (adapter_key, updated_at) VALUES ($1, $2) \
             ON CONFLICT (adapter_key) DO NOTHING",
        )
        .bind(adapter_key)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM adapter_health WHERE adapter_key = $1 FOR UPDATE")
            .bind(adapter_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
        let mut health = row_to_adapter_health(&row);
        adapter_health_reset(&mut health, node_id, now);
        save_adapter_health(&mut tx, &health).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(health)
    }

    async fn find_stale_resident_peers(&self, inactive_days: i64) -> Result<Vec<TgPeer>> {
        let rows = sqlx::query(
            "SELECT * FROM tg_peers WHERE resident_account_id IS NOT NULL AND (last_message_at IS NULL OR last_message_at < NOW() - ($1 || ' days')::interval)",
        )
        .bind(inactive_days)
        .fetch_all(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows.iter().map(Self::row_to_peer).collect())
    }

    async fn is_peer_blacklisted(&self, peer_id: i64, username: Option<&str>) -> Result<bool> {
        let pid_str = peer_id.to_string();
        let uname = username.unwrap_or_default().to_ascii_lowercase();
        let row = sqlx::query(
            "SELECT 1 FROM blacklist_rules WHERE (rule_type = 'peer_id' AND pattern = $1) OR (rule_type = 'username' AND LOWER(pattern) = $2) LIMIT 1",
        )
        .bind(pid_str)
        .bind(uname)
        .fetch_optional(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.is_some())
    }

    async fn blacklisted_peers(&self, peers: &[(i64, Option<String>)]) -> Result<std::collections::HashSet<i64>> {
        if peers.is_empty() {
            return Ok(Default::default());
        }
        let ids: Vec<String> = peers.iter().map(|(id, _)| id.to_string()).collect();
        let names: Vec<String> = peers.iter().filter_map(|(_, u)| u.as_ref().map(|u| u.to_ascii_lowercase())).collect();
        let rows = sqlx::query(
            "SELECT rule_type, LOWER(pattern) AS pattern FROM blacklist_rules \
             WHERE (rule_type = 'peer_id' AND pattern = ANY($1)) OR (rule_type = 'username' AND LOWER(pattern) = ANY($2))",
        )
        .bind(&ids)
        .bind(&names)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        let mut hit_ids = std::collections::HashSet::new();
        let mut hit_names = std::collections::HashSet::new();
        for r in &rows {
            let pattern: String = r.try_get("pattern").unwrap_or_default();
            match r.try_get::<String, _>("rule_type").unwrap_or_default().as_str() {
                "peer_id" => {
                    hit_ids.insert(pattern);
                }
                _ => {
                    hit_names.insert(pattern);
                }
            }
        }
        Ok(peers
            .iter()
            .filter(|(id, u)| {
                hit_ids.contains(&id.to_string()) || u.as_ref().is_some_and(|u| hit_names.contains(&u.to_ascii_lowercase()))
            })
            .map(|(id, _)| *id)
            .collect())
    }

    async fn add_blacklist_rule(&self, rule_type: &str, pattern: &str, reason: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO blacklist_rules (rule_type, pattern, reason) VALUES ($1, $2, $3) ON CONFLICT (pattern) DO NOTHING",
        )
        .bind(rule_type)
        .bind(pattern)
        .bind(reason)
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        if rule_type == "peer_id" {
            if let Ok(pid) = pattern.parse::<i64>() {
                self.set_peer_status(pid, "hidden").await?;
            }
        } else if rule_type == "username" {
            sqlx::query("UPDATE tg_peers SET status = 'hidden', updated_at = NOW() WHERE LOWER(username) = LOWER($1)")
                .bind(pattern.trim_start_matches('@'))
                .execute(&self.pg)
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }

    async fn list_blacklist_rules(&self) -> Result<Vec<(i64, String, String, String)>> {
        let rows = sqlx::query("SELECT id, rule_type, pattern, reason FROM blacklist_rules ORDER BY id DESC")
            .fetch_all(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| (r.get("id"), r.get("rule_type"), r.get("pattern"), r.get("reason")))
            .collect())
    }

    async fn upsert_group_settings(&self, s: &GroupSettings) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO group_settings (
                chat_id, chat_title, chat_username, owner_tg_uid, trigger_mode, auto_delete_secs,
                allow_public_index, safe_mode, search_enabled, search_max_units,
                search_rate_per_user_min, search_rate_per_chat_min, admin_exempt,
                welcome_config, captcha_enabled, shield_words,
                timed_ads, menu_config, chat_type, bot_is_admin, self_promo_enabled, capabilities,
                bot_permissions, collector_state, collector_verified_at, updated_at
            )
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,NOW())
            ON CONFLICT (chat_id) DO UPDATE SET
                chat_title = EXCLUDED.chat_title,
                chat_username = EXCLUDED.chat_username,
                trigger_mode = EXCLUDED.trigger_mode,
                auto_delete_secs = EXCLUDED.auto_delete_secs,
                allow_public_index = EXCLUDED.allow_public_index,
                safe_mode = EXCLUDED.safe_mode,
                search_enabled = EXCLUDED.search_enabled,
                search_max_units = EXCLUDED.search_max_units,
                search_rate_per_user_min = EXCLUDED.search_rate_per_user_min,
                search_rate_per_chat_min = EXCLUDED.search_rate_per_chat_min,
                admin_exempt = EXCLUDED.admin_exempt,
                welcome_config = EXCLUDED.welcome_config,
                captcha_enabled = EXCLUDED.captcha_enabled,
                shield_words = EXCLUDED.shield_words,
                timed_ads = EXCLUDED.timed_ads,
                menu_config = EXCLUDED.menu_config,
                chat_type = EXCLUDED.chat_type,
                bot_is_admin = EXCLUDED.bot_is_admin,
                self_promo_enabled = EXCLUDED.self_promo_enabled,
                capabilities = EXCLUDED.capabilities,
                bot_permissions = EXCLUDED.bot_permissions,
                collector_state = EXCLUDED.collector_state,
                collector_verified_at = EXCLUDED.collector_verified_at,
                updated_at = NOW()
            "#,
        )
        .bind(s.chat_id)
        .bind(&s.chat_title)
        .bind(&s.chat_username)
        .bind(s.owner_tg_uid)
        .bind(&s.trigger_mode)
        .bind(s.auto_delete_secs as i32)
        .bind(s.allow_public_index)
        .bind(s.safe_mode)
        .bind(s.search_enabled)
        .bind(s.search_max_units as i32)
        .bind(s.search_rate_per_user_min as i32)
        .bind(s.search_rate_per_chat_min as i32)
        .bind(s.admin_exempt)
        .bind(&s.welcome_config)
        .bind(s.captcha_enabled)
        .bind(&s.shield_words)
        .bind(&s.timed_ads)
        .bind(&s.menu_config)
        .bind(if s.chat_type.is_empty() { "group" } else { s.chat_type.as_str() })
        .bind(s.bot_is_admin)
        .bind(s.self_promo_enabled)
        .bind(&s.capabilities)
        .bind(&s.bot_permissions)
        .bind(&s.collector_state)
        .bind(s.collector_verified_at)
        .execute(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(())
    }

    async fn get_group_settings(&self, chat_id: i64) -> Result<Option<GroupSettings>> {
        let row = sqlx::query("SELECT * FROM group_settings WHERE chat_id = $1")
            .bind(chat_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.map(|r| GroupSettings {
            chat_id: r.get("chat_id"),
            chat_title: r.get("chat_title"),
            chat_username: r.get("chat_username"),
            owner_tg_uid: r.get("owner_tg_uid"),
            trigger_mode: r.get("trigger_mode"),
            auto_delete_secs: r.get::<i32, _>("auto_delete_secs") as u32,
            allow_public_index: r.get("allow_public_index"),
            safe_mode: r.get("safe_mode"),
            search_enabled: r.try_get::<bool, _>("search_enabled").unwrap_or(true),
            search_max_units: r.try_get::<i32, _>("search_max_units").unwrap_or(20) as u32,
            search_rate_per_user_min: r.try_get::<i32, _>("search_rate_per_user_min").unwrap_or(30) as u32,
            search_rate_per_chat_min: r.try_get::<i32, _>("search_rate_per_chat_min").unwrap_or(20) as u32,
            admin_exempt: r.try_get::<bool, _>("admin_exempt").unwrap_or(true),
            welcome_config: r.get("welcome_config"),
            captcha_enabled: r.get("captcha_enabled"),
            shield_words: r.get("shield_words"),
            timed_ads: r.get("timed_ads"),
            menu_config: r.get("menu_config"),
            capabilities: r.try_get("capabilities").unwrap_or(serde_json::json!({})),
            chat_type: r.try_get::<String, _>("chat_type").unwrap_or_default(),
            bot_is_admin: r.try_get::<bool, _>("bot_is_admin").unwrap_or(false),
            bot_permissions: r.try_get("bot_permissions").unwrap_or(serde_json::json!({})),
            collector_state: r.try_get::<String, _>("collector_state").unwrap_or_else(|_| "inactive".to_string()),
            collector_verified_at: r.try_get("collector_verified_at").ok(),
            self_promo_enabled: r.try_get::<bool, _>("self_promo_enabled").unwrap_or(false),
            created_at: r.try_get::<DateTime<Utc>, _>("created_at").ok(),
            updated_at: r.try_get::<DateTime<Utc>, _>("updated_at").ok(),
        }))
    }

    async fn list_group_settings(&self) -> Result<Vec<GroupSettings>> {
        let rows = sqlx::query("SELECT * FROM group_settings ORDER BY updated_at DESC NULLS LAST")
            .fetch_all(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(rows
            .iter()
            .map(|r| GroupSettings {
                chat_id: r.get("chat_id"),
                chat_title: r.get("chat_title"),
                chat_username: r.get("chat_username"),
                owner_tg_uid: r.get("owner_tg_uid"),
                trigger_mode: r.get("trigger_mode"),
                auto_delete_secs: r.get::<i32, _>("auto_delete_secs") as u32,
                allow_public_index: r.get("allow_public_index"),
                safe_mode: r.get("safe_mode"),
                search_enabled: r.try_get::<bool, _>("search_enabled").unwrap_or(true),
                search_max_units: r.try_get::<i32, _>("search_max_units").unwrap_or(20) as u32,
                search_rate_per_user_min: r.try_get::<i32, _>("search_rate_per_user_min").unwrap_or(30) as u32,
                search_rate_per_chat_min: r.try_get::<i32, _>("search_rate_per_chat_min").unwrap_or(20) as u32,
                admin_exempt: r.try_get::<bool, _>("admin_exempt").unwrap_or(true),
                welcome_config: r.get("welcome_config"),
                captcha_enabled: r.get("captcha_enabled"),
                shield_words: r.get("shield_words"),
                timed_ads: r.get("timed_ads"),
                menu_config: r.get("menu_config"),
                capabilities: r.try_get("capabilities").unwrap_or(serde_json::json!({})),
                chat_type: r.try_get::<String, _>("chat_type").unwrap_or_default(),
                bot_is_admin: r.try_get::<bool, _>("bot_is_admin").unwrap_or(false),
            bot_permissions: r.try_get("bot_permissions").unwrap_or(serde_json::json!({})),
            collector_state: r.try_get::<String, _>("collector_state").unwrap_or_else(|_| "inactive".to_string()),
            collector_verified_at: r.try_get("collector_verified_at").ok(),
                self_promo_enabled: r.try_get::<bool, _>("self_promo_enabled").unwrap_or(false),
                created_at: r.try_get::<DateTime<Utc>, _>("created_at").ok(),
                updated_at: r.try_get::<DateTime<Utc>, _>("updated_at").ok(),
            })
            .collect())
    }

    async fn list_group_settings_by_owner(&self, owner_tg_uid: i64) -> Result<Vec<GroupSettings>> {
        let rows = sqlx::query(
            "SELECT * FROM group_settings WHERE owner_tg_uid = $1 ORDER BY updated_at DESC",
        )
        .bind(owner_tg_uid)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| GroupSettings {
                chat_id: r.get("chat_id"),
                chat_title: r.get("chat_title"),
                chat_username: r.get("chat_username"),
                owner_tg_uid: r.get("owner_tg_uid"),
                chat_type: r.try_get::<String, _>("chat_type").unwrap_or_default(),
                trigger_mode: r.get("trigger_mode"),
                auto_delete_secs: r.get::<i32, _>("auto_delete_secs") as u32,
                allow_public_index: r.get("allow_public_index"),
                safe_mode: r.get("safe_mode"),
                search_enabled: r.try_get::<bool, _>("search_enabled").unwrap_or(true),
                search_max_units: r.try_get::<i32, _>("search_max_units").unwrap_or(20) as u32,
                search_rate_per_user_min: r.try_get::<i32, _>("search_rate_per_user_min").unwrap_or(30) as u32,
                search_rate_per_chat_min: r.try_get::<i32, _>("search_rate_per_chat_min").unwrap_or(20) as u32,
                admin_exempt: r.try_get::<bool, _>("admin_exempt").unwrap_or(true),
                welcome_config: r.get("welcome_config"),
                captcha_enabled: r.get("captcha_enabled"),
                shield_words: r.get("shield_words"),
                timed_ads: r.get("timed_ads"),
                menu_config: r.get("menu_config"),
                capabilities: r.try_get("capabilities").unwrap_or(serde_json::json!({})),
                bot_is_admin: r.try_get::<bool, _>("bot_is_admin").unwrap_or(false),
            bot_permissions: r.try_get("bot_permissions").unwrap_or(serde_json::json!({})),
            collector_state: r.try_get::<String, _>("collector_state").unwrap_or_else(|_| "inactive".to_string()),
            collector_verified_at: r.try_get("collector_verified_at").ok(),
                self_promo_enabled: r.try_get::<bool, _>("self_promo_enabled").unwrap_or(false),
                created_at: r.try_get::<DateTime<Utc>, _>("created_at").ok(),
                updated_at: r.try_get::<DateTime<Utc>, _>("updated_at").ok(),
            })
            .collect())
    }

    async fn list_active_ads(&self, include_nsfw: bool) -> Result<Vec<AdCampaign>> {
        let rows = sqlx::query(concat!(
            "SELECT ",
            ad_columns!(),
            " FROM ad_campaigns a \
             LEFT JOIN wallets w ON w.tg_user_id = a.owner_tg_uid \
             WHERE a.is_active = TRUE AND a.audit_status = 'approved' \
               AND (a.prepaid OR a.spent_day <> (NOW() AT TIME ZONE 'Asia/Shanghai')::date OR a.spent_today_cents < a.daily_budget_cents) \
               AND ($1 OR a.is_nsfw = FALSE) \
               AND (a.prepaid OR a.owner_tg_uid = 0 OR COALESCE(w.ad_balance_cents, 0) > 0)"
        ))
            .bind(include_nsfw)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad).collect())
    }

    async fn create_ad_campaign(&self, ad: AdCampaign) -> Result<i64> {
        let row = sqlx::query(
            r#"
            INSERT INTO ad_campaigns (owner_tg_uid, advertiser, placement, keywords, match_mode, title, target_url, is_nsfw, bid_cpm_cents, daily_budget_cents, audit_status, is_active, review_note, prepaid, order_id)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
            RETURNING id
            "#,
        )
        .bind(ad.owner_tg_uid)
        .bind(&ad.advertiser)
        .bind(&ad.placement)
        .bind(&ad.keywords)
        .bind(&ad.match_mode)
        .bind(&ad.title)
        .bind(&ad.target_url)
        .bind(ad.is_nsfw)
        .bind(ad.bid_cpm_cents)
        .bind(ad.daily_budget_cents)
        .bind(&ad.audit_status)
        .bind(ad.is_active)
        .bind(&ad.review_note)
        .bind(ad.prepaid)
        .bind(ad.order_id)
        .fetch_one(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.get("id"))
    }

    async fn charge_ad_impression(&self, campaign_id: i64) -> Result<()> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let Some(row) = sqlx::query(
            "SELECT owner_tg_uid, bid_cpm_cents, spend_remainder_millicents, prepaid, order_id FROM ad_campaigns WHERE id = $1 FOR UPDATE",
        )
        .bind(campaign_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        else {
            return Ok(());
        };
        let prepaid: bool = row.try_get("prepaid").unwrap_or(false);
        let order_id: Option<i64> = row.try_get("order_id").ok().flatten();
        if prepaid || order_id.is_some() {
            sqlx::query("UPDATE ad_campaigns SET impressions = impressions + 1 WHERE id = $1")
                .bind(campaign_id)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            tx.commit().await.map_err(db_err)?;
            return Ok(());
        }
        let owner: i64 = row.get("owner_tg_uid");
        let bid_cpm: i32 = row.get("bid_cpm_cents");
        let remainder: i32 = row.get("spend_remainder_millicents");

        // CPM is cents per 1000 impressions, i.e. `bid_cpm` millicents per impression.
        let acc = remainder as i64 + bid_cpm.max(0) as i64;
        let due_cents = acc / 1000;
        let new_remainder = (acc % 1000) as i32;

        let charged = if owner != 0 && due_cents > 0 {
            let wallet = Self::lock_wallet(&mut tx, owner).await?;
            let charged = due_cents.min(wallet.ad_balance_cents.max(0));
            if charged > 0 {
                sqlx::query("UPDATE wallets SET ad_balance_cents = ad_balance_cents - $2, updated_at = NOW() WHERE tg_user_id = $1")
                    .bind(owner)
                    .bind(charged)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
                sqlx::query(
                    r#"
                    INSERT INTO wallet_transactions (tx_id, tg_user_id, tx_kind, amount_cents, balance_kind, memo)
                    VALUES ('adspend:' || $1::text || ':' || (NOW() AT TIME ZONE 'Asia/Shanghai')::date::text, $2, 'ad_spend', $3, 'ad', 'campaign #' || $1::text || ' daily spend')
                    ON CONFLICT (tx_id) DO UPDATE SET amount_cents = wallet_transactions.amount_cents + EXCLUDED.amount_cents
                    "#,
                )
                .bind(campaign_id)
                .bind(owner)
                .bind(-charged)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            }
            charged
        } else {
            // House sponsorships are prepaid offline: track spend, bill nobody.
            due_cents
        };

        sqlx::query(
            r#"
            UPDATE ad_campaigns SET
                impressions = impressions + 1,
                spent_today_cents = CASE WHEN spent_day = (NOW() AT TIME ZONE 'Asia/Shanghai')::date THEN spent_today_cents + $2 ELSE $2 END,
                spent_day = (NOW() AT TIME ZONE 'Asia/Shanghai')::date,
                spend_remainder_millicents = $3,
                total_spent_cents = total_spent_cents + $2
            WHERE id = $1
            "#,
        )
        .bind(campaign_id)
        .bind(charged as i32)
        .bind(new_remainder)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn record_ad_click(&self, campaign_id: i64) -> Result<Option<String>> {
        let row = sqlx::query(
            "UPDATE ad_campaigns SET clicks = clicks + 1 WHERE id = $1 RETURNING target_url",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pg)
        .await
        .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row.map(|r| r.get("target_url")))
    }

    async fn create_payment_order(&self, order: &PaymentOrder) -> Result<()> {
        // X-14：写入必须幂等。重试/并发重放同一个 order_id 时，`MemoryStorage::create_payment_order`
        // 是「覆盖」语义（`insert` 同一 key），这里用 `ON CONFLICT (order_id) DO UPDATE` 对齐，
        // 保证两边对「同一 order_id 写两次」都返回 Ok 且最终状态一致。
        sqlx::query(
            r#"INSERT INTO payment_orders
               (order_id, tg_user_id, provider, amount_cents, fiat_currency, fiat_amount,
                token, network, trade_id, payment_url, receive_address, block_transaction_id,
                status, paid_cents, error, raw_create, raw_callback, created_at, expires_at, paid_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20)
               ON CONFLICT (order_id) DO UPDATE SET
                 tg_user_id = EXCLUDED.tg_user_id,
                 provider = EXCLUDED.provider,
                 amount_cents = EXCLUDED.amount_cents,
                 fiat_currency = EXCLUDED.fiat_currency,
                 fiat_amount = EXCLUDED.fiat_amount,
                 token = EXCLUDED.token,
                 network = EXCLUDED.network,
                 trade_id = EXCLUDED.trade_id,
                 payment_url = EXCLUDED.payment_url,
                 receive_address = EXCLUDED.receive_address,
                 block_transaction_id = EXCLUDED.block_transaction_id,
                 status = EXCLUDED.status,
                 paid_cents = EXCLUDED.paid_cents,
                 error = EXCLUDED.error,
                 raw_create = EXCLUDED.raw_create,
                 raw_callback = EXCLUDED.raw_callback,
                 created_at = EXCLUDED.created_at,
                 expires_at = EXCLUDED.expires_at,
                 paid_at = EXCLUDED.paid_at"#,
        )
        .bind(&order.order_id)
        .bind(order.tg_user_id)
        .bind(&order.provider)
        .bind(order.amount_cents)
        .bind(&order.fiat_currency)
        .bind(order.fiat_amount)
        .bind(&order.token)
        .bind(&order.network)
        .bind(&order.trade_id)
        .bind(&order.payment_url)
        .bind(&order.receive_address)
        .bind(&order.block_transaction_id)
        .bind(&order.status)
        .bind(order.paid_cents)
        .bind(&order.error)
        .bind(order.raw_create.clone())
        .bind(order.raw_callback.clone())
        .bind(order.created_at)
        .bind(order.expires_at)
        .bind(order.paid_at)
        .execute(&self.pg)
        .await
        .map_err(|e| {
            // migration 0064 的 partial unique index：同一 (tg_user_id, provider, amount_cents)
            // 只允许一个 open 单。并发双击时后到的那一单会撞上 23505；这里不当作存储故障，
            // 而是返回一个可辨识的错误，让 `PaymentService::create_order` 重读既有单。
            if let sqlx::Error::Database(db) = &e {
                if sqlx::error::DatabaseError::code(&**db).as_deref() == Some("23505") {
                    return SousouError::Internal(
                        "payment order conflict: an open order with the same amount already exists"
                            .into(),
                    );
                }
            }
            db_err(e)
        })?;
        Ok(())
    }

    async fn get_payment_order_by_order_id(&self, order_id: &str) -> Result<Option<PaymentOrder>> {
        let row = sqlx::query("SELECT * FROM payment_orders WHERE order_id = $1")
            .bind(order_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_payment_order))
    }

    async fn update_payment_order_created(
        &self,
        order_id: &str,
        trade_id: &str,
        payment_url: &str,
        receive_address: Option<&str>,
        actual_amount_usdt: Option<f64>,
        expires_at: Option<chrono::DateTime<chrono::Utc>>,
        raw: &serde_json::Value,
    ) -> Result<()> {
        let _ = actual_amount_usdt;
        sqlx::query(
            r#"UPDATE payment_orders SET
                 trade_id = $2, payment_url = $3, receive_address = $4,
                 status = 'pending', raw_create = $5, expires_at = $6
               WHERE order_id = $1"#,
        )
        .bind(order_id)
        .bind(trade_id)
        .bind(payment_url)
        .bind(receive_address)
        .bind(raw.clone())
        .bind(expires_at)
        .execute(&self.pg)
        .await
        .map_err(|e| {
            // X-14：回填 payment_url 让这一行进入「open 集」，会撞上 0064 的 partial unique
            // index —— 并发双击时另一个请求的同额单已经先变成 pending/有链接。这里返回
            // 可辨识的冲突错误，让 `PaymentService::create_order` 重读既有单。
            if let sqlx::Error::Database(db) = &e {
                if sqlx::error::DatabaseError::code(&**db).as_deref() == Some("23505") {
                    return SousouError::Internal(
                        "payment order conflict: an open order with the same amount already exists"
                            .into(),
                    );
                }
            }
            db_err(e)
        })?;
        Ok(())
    }

    async fn settle_payment_order(
        &self,
        order_id: &str,
        trade_id: &str,
        credit_cents: i64,
        block_transaction_id: Option<&str>,
        raw_callback: &str,
    ) -> Result<PaymentOrder> {
        if credit_cents <= 0 {
            return Err(SousouError::Internal("payment credit must be positive".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM payment_orders WHERE order_id = $1 FOR UPDATE")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Err(SousouError::NotFound(format!("payment order {order_id}")));
        };
        let mut order = Self::row_to_payment_order(&row);
        if order.status == "paid" {
            tx.rollback().await.map_err(db_err)?;
            return Ok(order);
        }
        if let Some(existing) = &order.trade_id {
            if existing != trade_id {
                return Err(SousouError::Internal("payment trade_id mismatch".into()));
            }
        }
        let tx_id = format!("epusdt:{}", trade_id);
        let fresh = Self::insert_ledger(
            &mut tx,
            &tx_id,
            order.tg_user_id,
            "usdt_deposit",
            BalanceKind::Ad,
            credit_cents,
            &format!("{} recharge {}", order.provider, trade_id),
        )
        .await?;
        if fresh {
            sqlx::query(
                r#"INSERT INTO wallets (tg_user_id, ad_balance_cents, total_recharged_cents)
                   VALUES ($1, $2, $2)
                   ON CONFLICT (tg_user_id) DO UPDATE SET
                     ad_balance_cents = wallets.ad_balance_cents + $2,
                     total_recharged_cents = wallets.total_recharged_cents + $2,
                     updated_at = NOW()"#,
            )
            .bind(order.tg_user_id)
            .bind(credit_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        let raw: serde_json::Value = serde_json::from_str(raw_callback).unwrap_or(serde_json::Value::Null);
        sqlx::query(
            r#"UPDATE payment_orders SET
                 status = 'paid', trade_id = COALESCE(trade_id, $2),
                 paid_cents = $3, block_transaction_id = COALESCE($4::text, block_transaction_id),
                 raw_callback = $5, paid_at = NOW()
               WHERE order_id = $1"#,
        )
        .bind(order_id)
        .bind(trade_id)
        .bind(credit_cents)
        .bind(block_transaction_id)
        .bind(raw)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        order.status = "paid".to_string();
        order.paid_cents = credit_cents;
        order.trade_id = Some(trade_id.to_string());
        if block_transaction_id.is_some() {
            order.block_transaction_id = block_transaction_id.map(str::to_string);
        }
        order.paid_at = Some(Utc::now());
        Ok(order)
    }

    async fn fail_payment_order(&self, order_id: &str, error: &str) -> Result<()> {
        sqlx::query(
            "UPDATE payment_orders SET status = 'failed', error = $2 WHERE order_id = $1 AND status <> 'paid'",
        )
        .bind(order_id)
        .bind(error)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_payment_orders_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<PaymentOrder>> {
        let rows = sqlx::query(
            "SELECT * FROM payment_orders WHERE tg_user_id = $1 ORDER BY created_at DESC LIMIT $2",
        )
        .bind(tg_user_id)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_payment_order).collect())
    }

    async fn find_open_payment_order(&self, tg_user_id: i64, provider: &str) -> Result<Option<PaymentOrder>> {
        let row = sqlx::query(
            r#"SELECT * FROM payment_orders
               WHERE tg_user_id = $1 AND provider = $2
                 AND status IN ('created','pending')
                 AND payment_url IS NOT NULL
                 AND (expires_at IS NULL OR expires_at > NOW())
                 AND created_at > NOW() - INTERVAL '15 minutes'
               ORDER BY created_at DESC LIMIT 1"#,
        )
        .bind(tg_user_id)
        .bind(provider)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_payment_order))
    }

    async fn expire_stale_payment_orders(&self) -> Result<usize> {
        let res = sqlx::query(
            r#"UPDATE payment_orders SET status = 'expired'
               WHERE status IN ('created','pending')
                 AND ((expires_at IS NOT NULL AND expires_at < NOW())
                      OR created_at < NOW() - INTERVAL '15 minutes')"#,
        )
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() as usize)
    }

    async fn mark_payment_order_expired(&self, order_id: &str) -> Result<()> {
        sqlx::query(
            "UPDATE payment_orders SET status = 'expired' WHERE order_id = $1 AND status IN ('created','pending')",
        )
        .bind(order_id)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_pending_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>> {
        let rows = sqlx::query(
            "SELECT * FROM payment_orders WHERE status = 'pending' AND trade_id IS NOT NULL ORDER BY created_at ASC LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_payment_order).collect())
    }

    async fn list_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>> {
        let rows = sqlx::query("SELECT * FROM payment_orders ORDER BY created_at DESC LIMIT $1")
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_payment_order).collect())
    }

    /// 全量充值订单汇总（不受 limit 截断）：一条聚合 SQL 出四列。
    async fn payment_orders_summary(&self) -> Result<PaymentOrdersSummary> {
        let row = sqlx::query(
            r#"
            SELECT COUNT(*)::bigint AS total,
                   COUNT(*) FILTER (WHERE status = 'pending')::bigint AS pending,
                   COUNT(*) FILTER (WHERE status = 'paid')::bigint AS paid,
                   COALESCE(SUM(paid_cents) FILTER (WHERE status = 'paid'), 0)::bigint AS paid_cents
            FROM payment_orders
            "#,
        )
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(PaymentOrdersSummary {
            total: row.get("total"),
            pending: row.get("pending"),
            paid: row.get("paid"),
            paid_cents: row.get("paid_cents"),
        })
    }

    async fn get_wallet(&self, tg_user_id: i64) -> Result<WalletAccount> {
        let row = sqlx::query("SELECT * FROM wallets WHERE tg_user_id = $1")
            .bind(tg_user_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(|e| SousouError::Storage(e.to_string()))?;
        Ok(row
            .map(|r| WalletAccount {
                tg_user_id: r.get("tg_user_id"),
                ad_balance_cents: r.get("ad_balance_cents"),
                earning_balance_cents: r.get("earning_balance_cents"),
                total_recharged_cents: r.get("total_recharged_cents"),
                total_earned_cents: r.get("total_earned_cents"),
            })
            .unwrap_or(WalletAccount {
                tg_user_id,
                ..Default::default()
            }))
    }

    async fn credit_ad_wallet(
        &self,
        tg_user_id: i64,
        cents: i64,
        tx_id: &str,
        memo: &str,
    ) -> Result<WalletAccount> {
        if cents <= 0 {
            return Err(SousouError::Internal("deposit amount must be positive".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let fresh = Self::insert_ledger(&mut tx, tx_id, tg_user_id, "usdt_deposit", BalanceKind::Ad, cents, memo).await?;
        if fresh {
            sqlx::query(
                r#"
                INSERT INTO wallets (tg_user_id, ad_balance_cents, total_recharged_cents)
                VALUES ($1, $2, $2)
                ON CONFLICT (tg_user_id) DO UPDATE SET
                    ad_balance_cents = wallets.ad_balance_cents + $2,
                    total_recharged_cents = wallets.total_recharged_cents + $2,
                    updated_at = NOW()
                "#,
            )
            .bind(tg_user_id)
            .bind(cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        self.get_wallet(tg_user_id).await
    }

    async fn swap_earning_to_ad_balance(&self, tg_user_id: i64, cents: i64) -> Result<WalletAccount> {
        if cents <= 0 {
            return Err(SousouError::Internal("swap amount must be positive".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let current = Self::lock_wallet(&mut tx, tg_user_id).await?;
        if current.earning_balance_cents < cents {
            return Err(SousouError::InsufficientBalance {
                required: cents,
                available: current.earning_balance_cents,
            });
        }
        sqlx::query(
            "UPDATE wallets SET earning_balance_cents = earning_balance_cents - $2, ad_balance_cents = ad_balance_cents + $2, updated_at = NOW() WHERE tg_user_id = $1",
        )
        .bind(tg_user_id)
        .bind(cents)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let swap_id = uuid::Uuid::new_v4();
        Self::insert_ledger(&mut tx, &format!("swap:{swap_id}:out"), tg_user_id, "earning_to_ad_swap", BalanceKind::Earning, -cents, "1:1 swap to ad balance").await?;
        Self::insert_ledger(&mut tx, &format!("swap:{swap_id}:in"), tg_user_id, "earning_to_ad_swap", BalanceKind::Ad, cents, "1:1 swap from earnings").await?;
        tx.commit().await.map_err(db_err)?;
        self.get_wallet(tg_user_id).await
    }

    // ------------------------------------------------------------------
    // Unified ad catalog (ad_slots) & order state machine (ad_orders)
    // ------------------------------------------------------------------

    async fn list_ad_slots(&self, include_disabled: bool) -> Result<Vec<AdSlot>> {
        let rows = sqlx::query(
            "SELECT id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                    target_chat, revenue_share_bps, rank_prices_cents, enabled \
             FROM ad_slots WHERE ($1 OR enabled = TRUE) ORDER BY id ASC",
        )
        .bind(include_disabled)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_slot).collect())
    }

    async fn get_ad_slot(&self, id: i64) -> Result<Option<AdSlot>> {
        let row = sqlx::query(
            "SELECT id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                    target_chat, revenue_share_bps, rank_prices_cents, enabled FROM ad_slots WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_ad_slot))
    }

    async fn upsert_ad_slot(&self, slot: &AdSlot) -> Result<AdSlot> {
        validate_ad_slot(slot)?;
        let key = slot.slot_key.trim();
        if key.is_empty() {
            return Err(SousouError::Config("ad_slot: slot_key 不能为空".into()));
        }
        let row = if slot.id > 0 {
            let row = sqlx::query(
                "UPDATE ad_slots SET slot_key=$2, name=$3, kind=$4, description=$5, price_cents=$6, \
                 duration_days=$7, capacity=$8, target_chat=$9, revenue_share_bps=$10, rank_prices_cents=$11, enabled=$12, updated_at=NOW() \
                 WHERE id=$1 RETURNING id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                 target_chat, revenue_share_bps, rank_prices_cents, enabled",
            )
            .bind(slot.id)
            .bind(key)
            .bind(slot.name.trim())
            .bind(slot.kind.trim())
            .bind(slot.description.trim())
            .bind(slot.price_cents)
            .bind(slot.duration_days)
            .bind(slot.capacity)
            .bind(slot.target_chat.trim())
            .bind(slot.revenue_share_bps)
            .bind(serde_json::json!(slot.rank_prices_cents))
            .bind(slot.enabled)
            .fetch_optional(&self.pg)
            .await
            .map_err(ad_slot_db_err)?;
            row.ok_or_else(|| SousouError::NotFound(format!("ad slot #{}", slot.id)))?
        } else {
            sqlx::query(
                "INSERT INTO ad_slots (slot_key, name, kind, description, price_cents, duration_days, capacity, target_chat, revenue_share_bps, rank_prices_cents, enabled) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) \
                 RETURNING id, slot_key, name, kind, description, price_cents, duration_days, capacity, target_chat, revenue_share_bps, rank_prices_cents, enabled",
            )
            .bind(key)
            .bind(slot.name.trim())
            .bind(slot.kind.trim())
            .bind(slot.description.trim())
            .bind(slot.price_cents)
            .bind(slot.duration_days)
            .bind(slot.capacity)
            .bind(slot.target_chat.trim())
            .bind(slot.revenue_share_bps)
            .bind(serde_json::json!(slot.rank_prices_cents))
            .bind(slot.enabled)
            .fetch_one(&self.pg)
            .await
            .map_err(ad_slot_db_err)?
        };
        Ok(Self::row_to_ad_slot(&row))
    }

    async fn delete_ad_slot(&self, id: i64) -> Result<bool> {
        let used: i64 = sqlx::query_scalar("SELECT COUNT(*)::bigint FROM ad_orders WHERE slot_id = $1")
            .bind(id)
            .fetch_one(&self.pg)
            .await
            .map_err(db_err)?;
        if used > 0 {
            return Ok(false);
        }
        let res = sqlx::query("DELETE FROM ad_slots WHERE id = $1")
            .bind(id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn create_ad_order(&self, owner_tg_uid: i64, draft: &AdOrderDraft) -> Result<AdOrder> {
        if owner_tg_uid <= 0 {
            return Err(SousouError::Config("ad_order: 用户无效".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let slot_row = sqlx::query(
            "SELECT id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                    target_chat, revenue_share_bps, rank_prices_cents, enabled FROM ad_slots WHERE id = $1 FOR UPDATE",
        )
        .bind(draft.slot_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
        let Some(slot_row) = slot_row else {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::NotFound(format!("ad slot #{}", draft.slot_id)));
        };
        let slot = Self::row_to_ad_slot(&slot_row);

        let request_key = draft.request_key.trim();
        if !request_key.is_empty() {
            let lock_key = format!("adorder:{}:{}", owner_tg_uid, request_key);
            sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1)::bigint)")
                .bind(&lock_key)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            if let Some(existing) = sqlx::query(
                "SELECT * FROM ad_orders WHERE owner_tg_uid = $1 AND request_key = $2",
            )
            .bind(owner_tg_uid)
            .bind(request_key)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?
            {
                tx.rollback().await.map_err(db_err)?;
                return Ok(Self::row_to_ad_order(&existing));
            }
        }
        if !slot.enabled {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("广告位暂未开放购买".into()));
        }
        validate_ad_order_draft(&slot, draft)?;

        let keyword = normalize_keyword(&draft.keyword);
        let target_chat = if !ad_kind_is_external(&slot.kind) {
            String::new()
        } else if draft.target_chat.trim().is_empty() {
            slot.target_chat.trim().to_string()
        } else {
            draft.target_chat.trim().to_string()
        };
        let is_keyword_rank = slot.kind == AD_KIND_KEYWORD_RANK;
        let rank_position = if is_keyword_rank { draft.rank_position } else { None };
        let unit_price = if let Some(rank) = rank_position {
            draft
                .quoted_price_cents
                .or_else(|| keyword_rank_price_cents(&slot, rank))
                .ok_or_else(|| SousouError::Config("ad_order: 关键词排名价格未配置".into()))?
        } else {
            slot.price_cents
        };
        if is_keyword_rank {
            let rank = rank_position.unwrap_or(0);
            let occupied: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::bigint FROM ad_orders WHERE kind = $1 AND lower(keyword) = $2 \
                 AND rank_position = $3 \
                 AND (status = 'pending_review' OR (status = 'active' AND ends_at > NOW()))",
            )
            .bind(AD_KIND_KEYWORD_RANK)
            .bind(&keyword)
            .bind(rank as i16)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if occupied > 0 {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config(
                    "该名次已售，请选择其他名次或订阅到期提醒".into(),
                ));
            }
        } else {
            let scoped_capacity = ad_capacity_scoped_by_keyword(&slot.kind, &keyword);
            let live_count: i64 = if scoped_capacity {
                sqlx::query_scalar(
                    "SELECT COUNT(*)::bigint FROM ad_orders WHERE slot_id = $1 AND lower(keyword) = $2 \
                     AND (status IN ('pending_review', 'dispatching', 'delivery_issue') \
                          OR (status = 'active' AND ends_at > NOW()))",
                )
                .bind(slot.id)
                .bind(&keyword)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?
            } else {
                sqlx::query_scalar(
                    "SELECT COUNT(*)::bigint FROM ad_orders WHERE slot_id = $1 \
                     AND (status IN ('pending_review', 'dispatching', 'delivery_issue') \
                          OR (status = 'active' AND ends_at > NOW()))",
                )
                .bind(slot.id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?
            };
            if live_count >= slot.capacity as i64 {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config("该广告位名额已满，请稍后购买".into()));
            }
        }

        let match_mode = if draft.match_mode.trim().is_empty() { "broad" } else { draft.match_mode.trim() };
        let pending_status = if unit_price > 0 {
            AD_ORDER_PENDING_PAYMENT
        } else {
            AD_ORDER_PENDING_REVIEW
        };
        let quote_expires_at = if is_keyword_rank {
            Some(Utc::now() + chrono::Duration::hours(AD_KEYWORD_QUOTE_TTL_HOURS))
        } else {
            None
        };
        let quote_snapshot = draft
            .quote_snapshot
            .clone()
            .unwrap_or_else(|| serde_json::json!({}));
        let row = sqlx::query(
            "INSERT INTO ad_orders \
             (owner_tg_uid, slot_id, request_key, slot_name, kind, price_cents, duration_days, target_chat, \
              rank_position, quote_expires_at, quote_snapshot, title, target_url, keyword, content, match_mode, is_nsfw, \
              revenue_share_bps, status) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19) \
             RETURNING *",
        )
        .bind(owner_tg_uid)
        .bind(slot.id)
        .bind(request_key)
        .bind(&slot.name)
        .bind(&slot.kind)
        .bind(unit_price)
        .bind(slot.duration_days)
        .bind(&target_chat)
        .bind(rank_position.map(|rank| rank as i16))
        .bind(quote_expires_at)
        .bind(&quote_snapshot)
        .bind(draft.title.trim())
        .bind(draft.target_url.trim())
        .bind(&keyword)
        .bind(draft.content.trim())
        .bind(match_mode)
        .bind(draft.is_nsfw)
        .bind(slot.revenue_share_bps)
        .bind(pending_status)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let order = Self::row_to_ad_order(&row);
        tx.commit().await.map_err(db_err)?;
        Ok(order)
    }

    async fn pay_ad_order(&self, id: i64, owner_tg_uid: i64) -> Result<AdOrder> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM ad_orders WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::NotFound(format!("ad order #{id}")));
        };
        let mut order = Self::row_to_ad_order(&row);
        if order.owner_tg_uid != owner_tg_uid {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::NotFound(format!("ad order #{id}")));
        }
        if order.status != AD_ORDER_PENDING_PAYMENT {
            tx.rollback().await.map_err(db_err)?;
            return Ok(order);
        }
        let slot_row = sqlx::query(
            "SELECT id, slot_key, name, kind, description, price_cents, duration_days, capacity, \
                    target_chat, revenue_share_bps, rank_prices_cents, enabled FROM ad_slots WHERE id = $1 FOR UPDATE",
        )
        .bind(order.slot_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
        let Some(slot_row) = slot_row else {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::NotFound(format!("ad slot #{}", order.slot_id)));
        };
        let slot = Self::row_to_ad_slot(&slot_row);
        if !slot.enabled {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("广告位暂未开放购买".into()));
        }
        if order.kind == AD_KIND_KEYWORD_RANK {
            let rank = order.rank_position.unwrap_or(0);
            let occupied: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::bigint FROM ad_orders WHERE id <> $1 AND kind = $2 \
                 AND lower(keyword) = $3 AND rank_position = $4 \
                 AND (status = 'pending_review' OR (status = 'active' AND ends_at > NOW()))",
            )
            .bind(order.id)
            .bind(AD_KIND_KEYWORD_RANK)
            .bind(&order.keyword)
            .bind(rank as i16)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if occupied > 0 {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config(
                    "该名次已售，请选择其他名次或订阅到期提醒".into(),
                ));
            }
        } else {
            let scoped_capacity = ad_capacity_scoped_by_keyword(&slot.kind, &order.keyword);
            let live_count: i64 = if scoped_capacity {
                sqlx::query_scalar(
                    "SELECT COUNT(*)::bigint FROM ad_orders WHERE id <> $1 AND slot_id = $2 AND lower(keyword) = $3 \
                     AND (status IN ('pending_review', 'dispatching', 'delivery_issue') \
                          OR (status = 'active' AND ends_at > NOW()))",
                )
                .bind(order.id)
                .bind(slot.id)
                .bind(&order.keyword)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?
            } else {
                sqlx::query_scalar(
                    "SELECT COUNT(*)::bigint FROM ad_orders WHERE id <> $1 AND slot_id = $2 \
                     AND (status IN ('pending_review', 'dispatching', 'delivery_issue') \
                          OR (status = 'active' AND ends_at > NOW()))",
                )
                .bind(order.id)
                .bind(slot.id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?
            };
            if live_count >= slot.capacity as i64 {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config("该广告位名额已满，请稍后购买".into()));
            }
        }
        if order.price_cents > 0 {
            let wallet = Self::lock_wallet(&mut tx, owner_tg_uid).await?;
            if wallet.ad_balance_cents < order.price_cents {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::InsufficientBalance {
                    required: order.price_cents,
                    available: wallet.ad_balance_cents,
                });
            }
            sqlx::query(
                "UPDATE wallets SET ad_balance_cents = ad_balance_cents - $2, updated_at = NOW() WHERE tg_user_id = $1",
            )
            .bind(owner_tg_uid)
            .bind(order.price_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            // 幂等命中（同一 adorder:{id}:pay 已入账）= 重复支付：整笔事务回滚，
            // 连同上方的 wallets 扣款一起撤销，避免"扣了钱但没有流水"的重复扣款。
            let fresh = Self::insert_ledger(
                &mut tx,
                &format!("adorder:{}:pay", order.id),
                owner_tg_uid,
                "ad_purchase",
                BalanceKind::Ad,
                -order.price_cents,
                &format!("购买广告位 {} #{}", order.slot_name, order.id),
            )
            .await?;
            if !fresh {
                tx.rollback().await.map_err(db_err)?;
                return Err(SousouError::Config("重复的广告订单支付键".into()));
            }
        }
        let updated = sqlx::query(
            "UPDATE ad_orders SET status = $2, updated_at = NOW() WHERE id = $1 RETURNING *",
        )
        .bind(order.id)
        .bind(AD_ORDER_PENDING_REVIEW)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        order = Self::row_to_ad_order(&updated);
        Ok(order)
    }

    async fn get_ad_order(&self, id: i64) -> Result<Option<AdOrder>> {
        let row = sqlx::query("SELECT * FROM ad_orders WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_ad_order))
    }

    async fn update_ad_order_creative(
        &self,
        id: i64,
        owner_tg_uid: i64,
        title: &str,
        target_url: &str,
        content: &str,
    ) -> Result<Option<AdOrder>> {
        validate_ad_order_creative(title, target_url, content)?;
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM ad_orders WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            tx.rollback().await.map_err(db_err)?;
            return Ok(None);
        };
        let order = Self::row_to_ad_order(&row);
        if order.owner_tg_uid != owner_tg_uid {
            tx.rollback().await.map_err(db_err)?;
            return Ok(None);
        }
        if !matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config(
                "订单已进入投放或终结，不能修改创意".into(),
            ));
        }
        let updated = sqlx::query(
            "UPDATE ad_orders SET title = $2, target_url = $3, content = $4, updated_at = NOW() \
             WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .bind(title.trim())
        .bind(target_url.trim())
        .bind(content.trim())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(Some(Self::row_to_ad_order(&updated)))
    }

    async fn list_ad_orders(
        &self,
        status: Option<&str>,
        owner_tg_uid: Option<i64>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let status = status.map(str::trim).filter(|s| !s.is_empty());
        let rows = sqlx::query(
            "SELECT * FROM ad_orders \
             WHERE ($1::text IS NULL OR status = $1) \
               AND ($2::bigint IS NULL OR owner_tg_uid = $2) \
             ORDER BY id DESC LIMIT $3",
        )
        .bind(status)
        .bind(owner_tg_uid)
        .bind(limit.clamp(1, 1000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_order).collect())
    }

    async fn list_ad_orders_for_keyword(
        &self,
        kind: &str,
        keyword: &str,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let keyword_norm = normalize_keyword(keyword);
        let rows = sqlx::query(
            "SELECT * FROM ad_orders WHERE kind = $1 AND lower(keyword) = $2 \
             ORDER BY id DESC LIMIT $3",
        )
        .bind(kind)
        .bind(keyword_norm)
        .bind(limit.clamp(1, 1000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_order).collect())
    }

    async fn list_active_keyword_rank_orders(
        &self,
        keyword: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let keyword_norm = normalize_keyword(keyword);
        if keyword_norm.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(
            "SELECT * FROM ad_orders \
             WHERE kind = 'keyword_rank' AND lower(keyword) = $1 AND status = 'active' \
               AND (starts_at IS NULL OR starts_at <= $2) AND ends_at > $2 \
             ORDER BY rank_position ASC NULLS LAST, id ASC LIMIT $3",
        )
        .bind(keyword_norm)
        .bind(now)
        .bind(limit.clamp(1, 1000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_order).collect())
    }

    async fn list_active_keyword_rank_candidates(
        &self,
        query: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let query_norm = normalize_keyword(query);
        if query_norm.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(
            "SELECT * FROM ad_orders \
             WHERE kind = 'keyword_rank' AND status = 'active' \
               AND (starts_at IS NULL OR starts_at <= $2) AND ends_at > $2 \
               AND btrim(keyword) <> '' \
               AND (lower(keyword) = $1 OR strpos($1, lower(keyword)) > 0) \
             ORDER BY (lower(keyword) = $1) DESC, length(lower(keyword)) DESC, \
                      rank_position ASC NULLS LAST, id ASC LIMIT $3",
        )
        .bind(query_norm)
        .bind(now)
        .bind(limit.clamp(1, 1000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad_order).collect())
    }

    async fn keyword_traffic_snapshot(
        &self,
        keyword: &str,
        capacity: i32,
        now: DateTime<Utc>,
    ) -> Result<KeywordTrafficSnapshot> {
        let keyword_norm = normalize_keyword(keyword);
        if keyword_norm.is_empty() {
            return Ok(KeywordTrafficSnapshot::empty(keyword_norm, capacity, now));
        }
        let (y0, y1) = HotWindow::Yesterday.range(now);
        let (d0, d1) = (y0 - chrono::Duration::days(1), y0);
        let (w0, w1) = HotWindow::SevenDays.range(now);
        let (pw0, pw1) = pricing_week_window(now);
        let since_30d = now - chrono::Duration::days(30);

        let search = sqlx::query(
            "SELECT \
               COUNT(*) FILTER (WHERE created_at >= $2 AND created_at < $3)::bigint AS yesterday, \
               COUNT(*) FILTER (WHERE created_at >= $4 AND created_at < $5)::bigint AS day_before, \
               COUNT(*) FILTER (WHERE created_at >= $6 AND created_at < $7)::bigint AS seven_day, \
               COUNT(DISTINCT tg_user_id) FILTER (WHERE created_at >= $6 AND created_at < $7 AND tg_user_id IS NOT NULL)::bigint AS searchers, \
               COUNT(*) FILTER (WHERE created_at >= $8 AND created_at < $9)::bigint AS pricing_week, \
               COUNT(DISTINCT tg_user_id) FILTER (WHERE created_at >= $8 AND created_at < $9 AND tg_user_id IS NOT NULL)::bigint AS pricing_searchers \
             FROM search_logs WHERE query_norm = $1",
        )
        .bind(&keyword_norm)
        .bind(y0)
        .bind(y1)
        .bind(d0)
        .bind(d1)
        .bind(w0)
        .bind(w1)
        .bind(pw0)
        .bind(pw1)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let events = sqlx::query(
            "SELECT \
               COUNT(*) FILTER (WHERE event_type = 'impression')::bigint AS impressions, \
               COUNT(*) FILTER (WHERE event_type = 'ad_click')::bigint AS clicks \
             FROM traffic_events WHERE matched_keyword_norm = $1 AND placement <> '' AND occurred_at >= $2 AND occurred_at < $3",
        )
        .bind(&keyword_norm)
        .bind(y0)
        .bind(y1)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let related = sqlx::query(
            "SELECT \
               COUNT(*) FILTER (WHERE occurred_at >= $2 AND occurred_at < $3)::bigint AS day_before, \
               COUNT(*) FILTER (WHERE occurred_at >= $3 AND occurred_at < $4)::bigint AS yesterday \
             FROM traffic_events \
             WHERE matched_keyword_norm = $1 AND event_type = 'impression' AND placement <> '' \
               AND query_norm <> '' AND query_norm <> matched_keyword_norm",
        )
        .bind(&keyword_norm)
        .bind(d0)
        .bind(y0)
        .bind(y1)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let orders = sqlx::query(
            "SELECT \
               COUNT(DISTINCT rank_position) FILTER (WHERE status = 'pending_review' OR (status = 'active' AND ends_at > $2))::bigint AS occupied, \
               COUNT(*) FILTER (WHERE status IN ('pending_review', 'active', 'completed') AND created_at >= $3)::bigint AS paid_30d \
             FROM ad_orders WHERE kind = 'keyword_rank' AND lower(keyword) = $1",
        )
        .bind(&keyword_norm)
        .bind(now)
        .bind(since_30d)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let last_paid_price_cents: Option<i64> = sqlx::query_scalar(
            "SELECT price_cents FROM ad_orders \
             WHERE kind = 'keyword_rank' AND lower(keyword) = $1 \
               AND status IN ('pending_review', 'active', 'completed') \
             ORDER BY created_at DESC, id DESC LIMIT 1",
        )
        .bind(&keyword_norm)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;

        let prefix = format!("keyword_rank:{keyword_norm}:");
        let reminder_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM ad_inventory_reminders \
             WHERE left(inventory_key, length($1)) = $1",
        )
        .bind(&prefix)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let occupied_ranks = orders.try_get::<i64, _>("occupied").unwrap_or(0).max(0) as usize;
        let open_ranks = (capacity.max(0) as usize).saturating_sub(occupied_ranks);
        Ok(KeywordTrafficSnapshot {
            keyword_norm,
            computed_at: now,
            yesterday_searches: search.get("yesterday"),
            day_before_searches: search.get("day_before"),
            seven_day_searches: search.get("seven_day"),
            seven_day_unique_searchers: search.get("searchers"),
            pricing_week_start: pw0,
            pricing_week_end: pw1,
            pricing_week_searches: search.get("pricing_week"),
            pricing_week_unique_searchers: search.get("pricing_searchers"),
            related_impressions_yesterday: related.try_get::<i64, _>("yesterday").unwrap_or(0),
            related_impressions_day_before: related.try_get::<i64, _>("day_before").unwrap_or(0),
            occupied_ranks,
            open_ranks,
            reminder_count,
            paid_orders_30d: orders.try_get::<i64, _>("paid_30d").unwrap_or(0),
            last_paid_price_cents,
            ad_impressions_yesterday: events.try_get::<i64, _>("impressions").unwrap_or(0),
            ad_clicks_yesterday: events.try_get::<i64, _>("clicks").unwrap_or(0),
        })
    }

    async fn record_traffic_events(&self, events: &[TrafficEvent]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let now = Utc::now();
        let mut touched_tasks: Vec<i64> = Vec::new();
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        // P-6：先收集需要回写时间线的 search_task（保持「每个 search_callback 事件一次」的重数），
        // 再统一做一次 `unnest($1)` 聚合 UPDATE，避免逐条 UPDATE 往返。
        for event in events {
            if event.surface == "search_callback" {
                if let Some(task_id) = event.search_task_id {
                    touched_tasks.push(task_id);
                }
            }
        }
        // P-6：多值 INSERT（每批 <= TRAFFIC_EVENTS_INSERT_CHUNK 行，24 列 * 500 远低于 pg 65535 参数上限）。
        // 列清单与每行 push_bind 顺序必须一一对应（与原逐条 INSERT 完全一致）。
        const TRAFFIC_EVENTS_INSERT_CHUNK: usize = 500;
        for chunk in events.chunks(TRAFFIC_EVENTS_INSERT_CHUNK) {
            let mut qb = sqlx::QueryBuilder::new(
                r#"INSERT INTO traffic_events
                    (event_type, occurred_at, received_at, tg_user_id, identity_source,
                     traffic_token, search_task_id, order_id, campaign_id, entry_kind, surface,
                     bot_username, source_chat_id, source_group_id, target_kind, target_ref,
                     target_url, placement, rank_position, query_norm, matched_keyword_norm,
                     attribution_level, meta, dedupe_key) "#,
            );
            qb.push_values(chunk.iter(), |mut row, event| {
                let occurred_at = event.occurred_at.unwrap_or(now);
                let received_at = event.received_at.unwrap_or(now);
                row.push_bind(&event.event_type)
                    .push_bind(occurred_at)
                    .push_bind(received_at)
                    .push_bind(event.tg_user_id)
                    .push_bind(&event.identity_source)
                    .push_bind(&event.traffic_token)
                    .push_bind(event.search_task_id)
                    .push_bind(event.order_id)
                    .push_bind(event.campaign_id)
                    .push_bind(&event.entry_kind)
                    .push_bind(&event.surface)
                    .push_bind(&event.bot_username)
                    .push_bind(event.source_chat_id)
                    .push_bind(event.source_group_id)
                    .push_bind(&event.target_kind)
                    .push_bind(&event.target_ref)
                    .push_bind(&event.target_url)
                    .push_bind(&event.placement)
                    .push_bind(event.rank_position.map(|rank| rank as i16))
                    .push_bind(&event.query_norm)
                    .push_bind(&event.matched_keyword_norm)
                    .push_bind(&event.attribution_level)
                    .push_bind(&event.meta)
                    .push_bind(&event.dedupe_key);
            });
            qb.push(" ON CONFLICT DO NOTHING");
            qb.build().execute(&mut *tx).await.map_err(db_err)?;
        }
        if !touched_tasks.is_empty() {
            // 一次 UPDATE 覆盖全部 touched_tasks；`cnt` 保留同一任务被多次命中的重数
            // （原逐条 UPDATE 会累加多次），语义与逐条等价。
            sqlx::query(
                r#"
                UPDATE search_tasks t SET
                    revision = t.revision + g.cnt,
                    interaction_count = t.interaction_count + g.cnt,
                    last_interaction_at = NOW(),
                    updated_at = NOW()
                FROM (
                    SELECT task_id, COUNT(*)::bigint AS cnt
                    FROM unnest($1::bigint[]) AS task_id
                    GROUP BY task_id
                ) g
                WHERE t.id = g.task_id
                "#,
            )
            .bind(&touched_tasks)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn list_traffic_events(
        &self,
        task_id: Option<i64>,
        order_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>> {
        let rows = sqlx::query(
            r#"
            SELECT * FROM traffic_events
            WHERE ($1::bigint IS NULL OR search_task_id = $1)
              AND ($2::bigint IS NULL OR order_id = $2)
            ORDER BY id ASC
            LIMIT $3
            "#,
        )
        .bind(task_id)
        .bind(order_id)
        .bind(limit.clamp(1, 5000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_traffic_event).collect())
    }

    async fn create_traffic_tokens(&self, tokens: &[TrafficToken]) -> Result<()> {
        if tokens.is_empty() {
            return Ok(());
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        // P-6：多值 INSERT（18 列 * 500 行仍在 pg 65535 参数上限内）；
        // `created_at` 用 `COALESCE(col, NOW())` 在 SQL 侧兜底，与原逐条语句等价。
        const TRAFFIC_TOKENS_INSERT_CHUNK: usize = 500;
        for chunk in tokens.chunks(TRAFFIC_TOKENS_INSERT_CHUNK) {
            let mut qb = sqlx::QueryBuilder::new(
                r#"INSERT INTO traffic_tokens
                    (token, purpose, creator_tg_uid, bot_id, bot_username, entry_kind,
                     search_task_id, order_id, campaign_id, source_chat_id, target_kind,
                     target_ref, target_url, meta, expires_at, single_use, used_at, created_at) "#,
            );
            qb.push_values(chunk.iter(), |mut row, token| {
                row.push_bind(&token.token)
                    .push_bind(&token.purpose)
                    .push_bind(token.creator_tg_uid)
                    .push_bind(token.bot_id)
                    .push_bind(&token.bot_username)
                    .push_bind(&token.entry_kind)
                    .push_bind(token.search_task_id)
                    .push_bind(token.order_id)
                    .push_bind(token.campaign_id)
                    .push_bind(token.source_chat_id)
                    .push_bind(&token.target_kind)
                    .push_bind(&token.target_ref)
                    .push_bind(&token.target_url)
                    .push_bind(&token.meta)
                    .push_bind(token.expires_at)
                    .push_bind(token.single_use)
                    .push_bind(token.used_at)
                    // 保留原 `COALESCE($18, NOW())` 语义：`created_at` 为 NOT NULL，
                    // NULL 时用 DB 时钟兜底。
                    .push("COALESCE(")
                    .push_bind_unseparated(token.created_at)
                    .push_unseparated(", NOW())");
            });
            qb.push(" ON CONFLICT (token) DO NOTHING");
            qb.build().execute(&mut *tx).await.map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    async fn get_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        let row = sqlx::query("SELECT * FROM traffic_tokens WHERE token = $1")
            .bind(token)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_traffic_token))
    }

    async fn consume_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM traffic_tokens WHERE token = $1 FOR UPDATE")
            .bind(token)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let mut record = Self::row_to_traffic_token(&row);
        // 可用性判定统一取 DB 时钟（NOW()），与同文件 `find_traffic_token_by_target` 的
        // `expires_at > NOW()` 以及本函数的 `UPDATE ... SET used_at = NOW()` 保持一致。
        let db_now = sqlx::query("SELECT NOW() AS now")
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?
            .get::<DateTime<Utc>, _>("now");
        if !record.is_usable(db_now) {
            return Ok(None);
        }
        if record.single_use {
            let used_at = Utc::now();
            sqlx::query("UPDATE traffic_tokens SET used_at = NOW() WHERE token = $1")
                .bind(token)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            record.used_at = Some(used_at);
        }
        tx.commit().await.map_err(db_err)?;
        Ok(Some(record))
    }

    async fn find_traffic_token_by_target(
        &self,
        purpose: &str,
        target_ref: &str,
    ) -> Result<Option<TrafficToken>> {
        let row = sqlx::query(
            r#"
            SELECT * FROM traffic_tokens
            WHERE purpose = $1 AND target_ref = $2
              AND (expires_at IS NULL OR expires_at > NOW())
              AND (NOT single_use OR used_at IS NULL)
            ORDER BY created_at DESC
            LIMIT 1
            "#,
        )
        .bind(purpose)
        .bind(target_ref)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_traffic_token))
    }

    async fn set_ad_inventory_reminder(
        &self,
        owner_tg_uid: i64,
        inventory_key: &str,
        subscribed: bool,
    ) -> Result<()> {
        let key = inventory_key.trim();
        if owner_tg_uid <= 0 || key.is_empty() {
            return Err(SousouError::Config("ad_reminder: 参数无效".into()));
        }
        if subscribed {
            sqlx::query(
                "INSERT INTO ad_inventory_reminders (owner_tg_uid, inventory_key) VALUES ($1, $2) \
                 ON CONFLICT (owner_tg_uid, inventory_key) DO NOTHING",
            )
            .bind(owner_tg_uid)
            .bind(key)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        } else {
            sqlx::query("DELETE FROM ad_inventory_reminders WHERE owner_tg_uid = $1 AND inventory_key = $2")
                .bind(owner_tg_uid)
                .bind(key)
                .execute(&self.pg)
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }

    async fn list_ad_inventory_reminders(&self, owner_tg_uid: i64) -> Result<Vec<String>> {
        let rows = sqlx::query_scalar(
            "SELECT inventory_key FROM ad_inventory_reminders WHERE owner_tg_uid = $1 ORDER BY inventory_key",
        )
        .bind(owner_tg_uid)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows)
    }

    async fn count_ad_inventory_reminders(&self, inventory_key: &str) -> Result<i64> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM ad_inventory_reminders WHERE inventory_key = $1",
        )
        .bind(inventory_key.trim())
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(count)
    }

    async fn review_ad_order(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdOrder>> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM ad_orders WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            tx.rollback().await.map_err(db_err)?;
            return Ok(None);
        };
        let order = Self::row_to_ad_order(&row);
        if order.status != AD_ORDER_PENDING_REVIEW {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config(format!(
                "订单当前状态为 {}，不能审核",
                order.status
            )));
        }
        if approve && order.kind == AD_KIND_KEYWORD_RANK && order.target_url.trim().is_empty() {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config(
                "关键词排名订单缺少投放链接，待补全创意后再审核".into(),
            ));
        }
        let note = note.trim();
        let updated = if approve {
            if order.kind == AD_KIND_KEYWORD_RANK {
                // 固定名次库存：直接激活订单，不创建通用竞价影子。
                let updated = sqlx::query(
                    "UPDATE ad_orders SET status = 'active', review_note = $2, reviewed_at = NOW(), \
                     starts_at = NOW(), ends_at = NOW() + ($3::int * INTERVAL '1 day'), delivered_at = NOW(), \
                     updated_at = NOW() WHERE id = $1 RETURNING *",
                )
                .bind(order.id)
                .bind(note)
                .bind(order.duration_days)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
                Self::row_to_ad_order(&updated)
            } else if let Some(placement) = ad_placement_for_kind(&order.kind) {
                let keywords: Vec<String> = if order.keyword.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![order.keyword.trim().to_string()]
                };
                let bid_weight = (order.price_cents / (order.duration_days.max(1) as i64))
                    .clamp(1, i32::MAX as i64) as i32;
                let campaign = sqlx::query(
                    "INSERT INTO ad_campaigns \
                     (owner_tg_uid, advertiser, placement, keywords, match_mode, title, target_url, is_nsfw, \
                      bid_cpm_cents, daily_budget_cents, audit_status, is_active, review_note, prepaid, order_id) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,0,'approved',TRUE,'',TRUE,$10) RETURNING id",
                )
                .bind(order.owner_tg_uid)
                .bind(format!("UID:{}", order.owner_tg_uid))
                .bind(placement)
                .bind(&keywords)
                .bind(&order.match_mode)
                .bind(&order.title)
                .bind(&order.target_url)
                .bind(order.is_nsfw)
                .bind(bid_weight)
                .bind(order.id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
                let _campaign_id: i64 = campaign.get("id");
                let updated = sqlx::query(
                    "UPDATE ad_orders SET status = 'active', review_note = $2, reviewed_at = NOW(), \
                     starts_at = NOW(), ends_at = NOW() + ($3::int * INTERVAL '1 day'), delivered_at = NOW(), \
                     updated_at = NOW() WHERE id = $1 RETURNING *",
                )
                .bind(order.id)
                .bind(note)
                .bind(order.duration_days)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
                Self::row_to_ad_order(&updated)
            } else {
                let updated = sqlx::query(
                    "UPDATE ad_orders SET status = 'dispatching', review_note = $2, reviewed_at = NOW(), \
                     updated_at = NOW() WHERE id = $1 RETURNING *",
                )
                .bind(order.id)
                .bind(note)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
                Self::row_to_ad_order(&updated)
            }
        } else {
            let updated = sqlx::query(
                "UPDATE ad_orders SET status = 'rejected', review_note = $2, reviewed_at = NOW(), \
                 refunded_at = NOW(), updated_at = NOW() WHERE id = $1 RETURNING *",
            )
            .bind(order.id)
            .bind(note)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            Self::refund_ad_order_wallet(&mut tx, &order).await?;
            Self::row_to_ad_order(&updated)
        };
        tx.commit().await.map_err(db_err)?;
        Ok(Some(updated))
    }

    async fn mark_ad_order_delivered(&self, id: i64, message_id: Option<i64>) -> Result<Option<AdOrder>> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM ad_orders WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            tx.rollback().await.map_err(db_err)?;
            return Ok(None);
        };
        let order = Self::row_to_ad_order(&row);
        if !order.is_external()
            || !matches!(order.status.as_str(), AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE)
        {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("只有待投放/投放异常的外部广告订单可以确认投放".into()));
        }
        let updated = sqlx::query(
            "UPDATE ad_orders SET status = 'active', starts_at = NOW(), \
             ends_at = NOW() + ($3::int * INTERVAL '1 day'), delivered_at = NOW(), \
             delivery_message_id = COALESCE($2, delivery_message_id), delivery_error = '', updated_at = NOW() \
             WHERE id = $1 RETURNING *",
        )
        .bind(order.id)
        .bind(message_id)
        .bind(order.duration_days)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(Some(Self::row_to_ad_order(&updated)))
    }

    async fn mark_ad_order_delivery_issue(&self, id: i64, error: &str) -> Result<Option<AdOrder>> {
        let row = sqlx::query(
            "UPDATE ad_orders SET status = 'delivery_issue', delivery_error = $2, updated_at = NOW() \
             WHERE id = $1 AND status IN ('dispatching', 'delivery_issue') \
               AND kind IN ('group_pinned_carousel', 'channel_ad') RETURNING *",
        )
        .bind(id)
        .bind(error.trim())
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_ad_order))
    }

    async fn refund_ad_order(&self, id: i64, note: &str) -> Result<Option<AdOrder>> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query("SELECT * FROM ad_orders WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            tx.rollback().await.map_err(db_err)?;
            return Ok(None);
        };
        let order = Self::row_to_ad_order(&row);
        if matches!(order.status.as_str(), AD_ORDER_REFUNDED | AD_ORDER_REJECTED) {
            tx.rollback().await.map_err(db_err)?;
            return Ok(Some(order));
        }
        if matches!(order.status.as_str(), AD_ORDER_ACTIVE | AD_ORDER_COMPLETED) {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("已开始投放的订单不能直接退款".into()));
        }
        if order.status == AD_ORDER_PENDING_PAYMENT {
            tx.rollback().await.map_err(db_err)?;
            return Err(SousouError::Config("未支付订单不能退款".into()));
        }
        let updated = sqlx::query(
            "UPDATE ad_orders SET status = 'refunded', refunded_at = NOW(), \
             review_note = COALESCE(NULLIF($2, ''), review_note), updated_at = NOW() \
             WHERE id = $1 RETURNING *",
        )
        .bind(order.id)
        .bind(note.trim())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        Self::refund_ad_order_wallet(&mut tx, &order).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(Some(Self::row_to_ad_order(&updated)))
    }

    async fn expire_ad_orders(&self, now: DateTime<Utc>) -> Result<u64> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let rows = sqlx::query(
            "SELECT id FROM ad_orders WHERE status = 'active' AND ends_at IS NOT NULL AND ends_at <= $1 FOR UPDATE",
        )
        .bind(now)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let ids: Vec<i64> = rows.iter().map(|r| r.get("id")).collect();
        if ids.is_empty() {
            tx.rollback().await.map_err(db_err)?;
            return Ok(0);
        }
        sqlx::query("UPDATE ad_orders SET status = 'completed', updated_at = NOW() WHERE id = ANY($1)")
            .bind(&ids)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        sqlx::query("UPDATE ad_campaigns SET is_active = FALSE WHERE order_id = ANY($1)")
            .bind(&ids)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(ids.len() as u64)
    }

    async fn list_ad_revenue_candidates(&self) -> Result<Vec<AdRevenueCandidate>> {
        let rows = sqlx::query(
            // LATERAL + LIMIT 1：chat_id→username 的 OR 匹配可能命中多行 group_settings，
            // 用 LATERAL 保证每个 order 至多产出一条候选（与 memory 侧 `.find()` 取首条同口径）。
            "SELECT o.id AS order_id, o.slot_id, o.slot_name, o.target_chat, \
                    g.owner_tg_uid AS beneficiary_uid, o.price_cents, o.revenue_share_bps \
             FROM ad_orders o \
             JOIN LATERAL ( \
                 SELECT gs.owner_tg_uid FROM group_settings gs \
                 WHERE gs.owner_tg_uid > 0 AND ( \
                     gs.chat_id::text = btrim(o.target_chat) \
                     OR (btrim(o.target_chat) LIKE '@%' \
                         AND lower(ltrim(COALESCE(gs.chat_username, ''), '@')) = lower(substring(btrim(o.target_chat) FROM 2))) \
                 ) \
                 ORDER BY gs.chat_id \
                 LIMIT 1 \
             ) g ON TRUE \
             WHERE o.status IN ('active', 'completed') \
               AND o.revenue_share_bps > 0 AND btrim(o.target_chat) <> '' \
               AND g.owner_tg_uid > 0 \
               AND NOT EXISTS ( \
                   SELECT 1 FROM wallet_transactions w \
                   WHERE w.tx_id = 'adrev:order:' || o.id::text \
               )",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| AdRevenueCandidate {
                order_id: r.get("order_id"),
                slot_id: r.get("slot_id"),
                slot_name: r.get("slot_name"),
                target_chat: r.get("target_chat"),
                beneficiary_uid: r.get("beneficiary_uid"),
                price_cents: r.get("price_cents"),
                revenue_share_bps: r.get("revenue_share_bps"),
            })
            .collect())
    }

    async fn record_search_log(
        &self,
        tg_user_id: Option<i64>,
        source_group_id: Option<i64>,
        bot_username: &str,
        query: &str,
        category: &str,
        result_count: usize,
        latency_ms: u64,
        chat_type: &str,
    ) -> Result<()> {
        let query_norm = normalize_keyword(query);
        let _ = sqlx::query(
            "INSERT INTO search_logs (tg_user_id, source_group_id, bot_username, query_raw, query_norm, category, result_count, latency_ms, source_chat_type) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
        )
        .bind(tg_user_id)
        .bind(source_group_id)
        .bind(bot_username)
        .bind(query)
        .bind(&query_norm)
        .bind(category)
        .bind(result_count as i32)
        .bind(latency_ms as i32)
        .bind(chat_type)
        .execute(&self.pg)
        .await;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn record_search_log_ext(
        &self,
        tg_user_id: Option<i64>,
        source_group_id: Option<i64>,
        bot_username: &str,
        query: &str,
        category: &str,
        result_count: usize,
        latency_ms: u64,
        chat_type: &str,
        branch: &str,
        bot_profile: &str,
        section: &str,
        result_source: &str,
        search_task_id: Option<i64>,
    ) -> Result<()> {
        let query_norm = normalize_keyword(query);
        let _ = sqlx::query(
            "INSERT INTO search_logs (tg_user_id, source_group_id, bot_username, query_raw, query_norm, category, result_count, latency_ms, source_chat_type, branch, bot_profile, section, result_source, search_task_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14) ON CONFLICT DO NOTHING",
        )
        .bind(tg_user_id)
        .bind(source_group_id)
        .bind(bot_username)
        .bind(query)
        .bind(&query_norm)
        .bind(category)
        .bind(result_count as i32)
        .bind(latency_ms as i32)
        .bind(chat_type)
        .bind(branch)
        .bind(bot_profile)
        .bind(section)
        .bind(result_source)
        .bind(search_task_id)
        .execute(&self.pg)
        .await;
        Ok(())
    }

    async fn put_query_token(&self, token: &str, query: &str) -> Result<()> {
        let mut conn = self.redis.clone();
        let _: () = conn
            .set_ex(format!("sousou:qtok:{token}"), query, 30 * 24 * 3600)
            .await
            .map_err(|e| SousouError::Storage(format!("redis set query token failed: {e}")))?;
        Ok(())
    }

    async fn get_query_token(&self, token: &str) -> Result<Option<String>> {
        let mut conn = self.redis.clone();
        conn.get(format!("sousou:qtok:{token}"))
            .await
            .map_err(|e| SousouError::Storage(format!("redis get query token failed: {e}")))
    }

    async fn delete_query_token(&self, token: &str) -> Result<()> {
        // 交互令牌一次性消费：DEL 掉与 put_query_token 相同的键，后续点击查不到。
        let mut conn = self.redis.clone();
        let _: i64 = redis::cmd("DEL")
            .arg(format!("sousou:qtok:{token}"))
            .query_async(&mut conn)
            .await
            .map_err(|e| SousouError::Storage(format!("redis del query token failed: {e}")))?;
        Ok(())
    }

    async fn get_user_recent_queries(&self, tg_user_id: i64, limit: usize) -> Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT query_raw FROM search_logs WHERE tg_user_id = $1 ORDER BY id DESC LIMIT $2",
        )
        .bind(tg_user_id)
        .bind((limit * 2) as i64)
        .fetch_all(&self.pg)
        .await
        .unwrap_or_default();

        let mut out = Vec::new();
        for r in rows {
            let q: String = r.get("query_raw");
            if !out.contains(&q) {
                out.push(q);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    async fn list_user_traffic_events(
        &self,
        tg_user_id: i64,
        since: Option<DateTime<Utc>>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>> {
        let rows = sqlx::query(
            r#"
            SELECT * FROM traffic_events
            WHERE tg_user_id = $1
              AND ($2::timestamptz IS NULL OR COALESCE(occurred_at, received_at) >= $2)
            ORDER BY id DESC
            LIMIT $3
            "#,
        )
        .bind(tg_user_id)
        .bind(since)
        .bind(limit.clamp(1, 5000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_traffic_event).collect())
    }

    async fn get_documents_batch(&self, doc_ids: &[String]) -> Result<HashMap<String, IndexedDocument>> {
        if doc_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query("SELECT * FROM indexed_documents WHERE doc_id = ANY($1)")
            .bind(doc_ids)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| {
                let d = Self::row_to_doc(r);
                (d.doc_id.clone(), d)
            })
            .collect())
    }

    async fn get_user_preference(&self, tg_user_id: i64) -> Result<Option<UserPreference>> {
        let row = sqlx::query("SELECT * FROM user_preferences WHERE tg_user_id = $1")
            .bind(tg_user_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.map(|r| UserPreference {
            tg_user_id: r.get("tg_user_id"),
            city: r.get("city"),
            domains: r.get("domains"),
            content_types: r.get("content_types"),
            languages: r.get("languages"),
            digest_subscribed: r.get("digest_subscribed"),
            notifications_enabled: r.get("notifications_enabled"),
            updated_at: r.get("updated_at"),
        }))
    }

    async fn upsert_user_preference(&self, pref: &UserPreference) -> Result<UserPreference> {
        let row = normalize_user_preference(pref.clone());
        let saved = sqlx::query(
            r#"
            INSERT INTO user_preferences
                (tg_user_id, city, domains, content_types, languages, digest_subscribed, notifications_enabled, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, NOW())
            ON CONFLICT (tg_user_id) DO UPDATE SET
                city = EXCLUDED.city,
                domains = EXCLUDED.domains,
                content_types = EXCLUDED.content_types,
                languages = EXCLUDED.languages,
                digest_subscribed = EXCLUDED.digest_subscribed,
                notifications_enabled = EXCLUDED.notifications_enabled,
                updated_at = NOW()
            RETURNING *
            "#,
        )
        .bind(row.tg_user_id)
        .bind(&row.city)
        .bind(&row.domains)
        .bind(&row.content_types)
        .bind(&row.languages)
        .bind(row.digest_subscribed)
        .bind(row.notifications_enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(UserPreference {
            tg_user_id: saved.get("tg_user_id"),
            city: saved.get("city"),
            domains: saved.get("domains"),
            content_types: saved.get("content_types"),
            languages: saved.get("languages"),
            digest_subscribed: saved.get("digest_subscribed"),
            notifications_enabled: saved.get("notifications_enabled"),
            updated_at: saved.get("updated_at"),
        })
    }

    async fn clear_user_preference(&self, tg_user_id: i64) -> Result<()> {
        sqlx::query("DELETE FROM user_preferences WHERE tg_user_id = $1")
            .bind(tg_user_id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn get_user_session(&self, tg_user_id: i64, surface: &str) -> Result<Option<UserSession>> {
        let row = sqlx::query("SELECT * FROM user_sessions WHERE tg_user_id = $1 AND surface = $2")
            .bind(tg_user_id)
            .bind(surface)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.map(|r| UserSession {
            tg_user_id: r.get("tg_user_id"),
            surface: r.get("surface"),
            round: r.get::<i32, _>("round").max(0) as usize,
            seen_keys: r.get("seen_keys"),
            updated_at: r.get("updated_at"),
        }))
    }

    async fn upsert_user_session(&self, session: &UserSession) -> Result<UserSession> {
        let round = session.round.min(i32::MAX as usize) as i32;
        let row = sqlx::query(
            r#"
            INSERT INTO user_sessions (tg_user_id, surface, round, seen_keys, updated_at)
            VALUES ($1, $2, $3, $4, NOW())
            ON CONFLICT (tg_user_id, surface) DO UPDATE SET
                round = EXCLUDED.round,
                seen_keys = EXCLUDED.seen_keys,
                updated_at = NOW()
            RETURNING *
            "#,
        )
        .bind(session.tg_user_id)
        .bind(&session.surface)
        .bind(round)
        .bind(&session.seen_keys)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(UserSession {
            tg_user_id: row.get("tg_user_id"),
            surface: row.get("surface"),
            round: row.get::<i32, _>("round").max(0) as usize,
            seen_keys: row.get("seen_keys"),
            updated_at: row.get("updated_at"),
        })
    }

    async fn upsert_annotations(&self, annotations: &[Annotation]) -> Result<usize> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut written = 0usize;
        for item in annotations {
            if item.key.trim().is_empty() || item.subject_id.trim().is_empty() {
                continue;
            }
            let value = serde_json::to_value(&item.value).unwrap_or(serde_json::Value::Null);
            let existing_rows = sqlx::query(
                "SELECT id, value, confidence, source, source_version, evidence FROM annotations \
                 WHERE subject_type = $1 AND subject_id = $2 AND key = $3 AND status = 'active' FOR UPDATE",
            )
            .bind(item.subject_type.as_str())
            .bind(&item.subject_id)
            .bind(&item.key)
            .fetch_all(&mut *tx)
            .await
            .map_err(db_err)?;
            let existing: Vec<(i64, Annotation)> = existing_rows
                .into_iter()
                .map(|row| {
                    let id: i64 = row.get("id");
                    let raw_value: serde_json::Value = row.get("value");
                    let value = serde_json::from_value::<AnnotationValue>(raw_value)
                        .unwrap_or_else(|_| AnnotationValue::Text(String::new()));
                    (
                        id,
                        Annotation {
                            id,
                            subject_type: item.subject_type,
                            subject_id: item.subject_id.clone(),
                            key: item.key.clone(),
                            value,
                            confidence: row.get("confidence"),
                            source: AnnotationSource::from_str(&row.get::<String, _>("source"))
                                .unwrap_or(AnnotationSource::Rule),
                            source_version: row.get("source_version"),
                            evidence: row.get("evidence"),
                            status: AnnotationStatus::Active,
                            created_at: None,
                            updated_at: None,
                            expires_at: None,
                        },
                    )
                })
                .collect();
            if existing.iter().any(|(_, r)| {
                r.value == item.value
                    && r.source == item.source
                    && r.source_version == item.source_version
                    && r.evidence == item.evidence
                    && (r.confidence - item.confidence).abs() < f64::EPSILON
            }) {
                continue;
            }
            // 来源优先级守卫：低优先级不得覆盖高优先级 active；硬红线按 can_supersede 保护。
            if !existing.is_empty() && !existing.iter().all(|(_, r)| can_supersede(item, r)) {
                continue;
            }
            for (id, _) in &existing {
                sqlx::query("UPDATE annotations SET status = 'superseded', updated_at = NOW() WHERE id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(db_err)?;
            }
            sqlx::query(
                "INSERT INTO annotations \
                 (subject_type, subject_id, key, value, confidence, source, source_version, evidence, status, created_at, updated_at, expires_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'active', NOW(), NOW(), $9)",
            )
            .bind(item.subject_type.as_str())
            .bind(&item.subject_id)
            .bind(&item.key)
            .bind(&value)
            .bind(item.confidence.clamp(0.0, 1.0))
            .bind(item.source.as_str())
            .bind(&item.source_version)
            .bind(&item.evidence)
            .bind(item.expires_at)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            written += 1;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(written)
    }

    async fn retire_annotations_except(
        &self,
        subject_type: &str,
        subject_id: &str,
        source: AnnotationSource,
        keep_keys: &[String],
    ) -> Result<usize> {
        let result = sqlx::query(
            "UPDATE annotations SET status = 'retired', updated_at = NOW() \
             WHERE subject_type = $1 AND subject_id = $2 AND source = $3 AND status = 'active' \
             AND NOT (key = ANY($4))",
        )
        .bind(subject_type)
        .bind(subject_id)
        .bind(source.as_str())
        .bind(keep_keys)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() as usize)
    }

    async fn list_annotations(&self, subject_type: &str, subject_id: &str) -> Result<Vec<Annotation>> {
        let rows = sqlx::query(
            "SELECT * FROM annotations WHERE subject_type = $1 AND subject_id = $2 AND status = 'active' ORDER BY key ASC",
        )
        .bind(subject_type)
        .bind(subject_id)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let raw_value: serde_json::Value = r.get("value");
                let value = serde_json::from_value::<AnnotationValue>(raw_value)
                    .unwrap_or_else(|_| AnnotationValue::Text(String::new()));
                Annotation {
                    id: r.get("id"),
                    subject_type: SubjectType::from_str(&r.get::<String, _>("subject_type"))
                        .unwrap_or(SubjectType::Content),
                    subject_id: r.get("subject_id"),
                    key: r.get("key"),
                    value,
                    confidence: r.get("confidence"),
                    source: AnnotationSource::from_str(&r.get::<String, _>("source"))
                        .unwrap_or(AnnotationSource::Rule),
                    source_version: r.get("source_version"),
                    evidence: r.get("evidence"),
                    status: AnnotationStatus::from_str(&r.get::<String, _>("status"))
                        .unwrap_or(AnnotationStatus::Active),
                    created_at: Some(r.get("created_at")),
                    updated_at: Some(r.get("updated_at")),
                    expires_at: r.get("expires_at"),
                }
            })
            .collect())
    }

    async fn get_metrics(&self) -> Result<SystemMetrics> {
        let peers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tg_peers")
            .fetch_one(&self.pg)
            .await
            .unwrap_or(0);
        let docs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM indexed_documents")
            .fetch_one(&self.pg)
            .await
            .unwrap_or(0);
        let videos: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM indexed_documents WHERE doc_kind = 'video'")
                .fetch_one(&self.pg)
                .await
                .unwrap_or(0);
        let queued: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM crawl_submissions WHERE state = 'queued'")
                .fetch_one(&self.pg)
                .await
                .unwrap_or(0);
        let accounts: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM crawler_accounts WHERE status = 'healthy'")
                .fetch_one(&self.pg)
                .await
                .unwrap_or(0);
        let ads: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM ad_campaigns WHERE is_active = TRUE")
                .fetch_one(&self.pg)
                .await
                .unwrap_or(0);
        // 北京时间自然日（UTC+8）当天零点起算，与 memory 侧口径一致。
        let queries: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM search_logs \
             WHERE created_at >= (date_trunc('day', NOW() AT TIME ZONE 'Asia/Shanghai')) AT TIME ZONE 'Asia/Shanghai'",
        )
        .fetch_one(&self.pg)
        .await
        .unwrap_or(0);

        let states = sqlx::query("SELECT state, COUNT(*) AS n FROM crawl_submissions GROUP BY state")
            .fetch_all(&self.pg)
            .await
            .unwrap_or_default();
        let count_state = |state: &str| -> usize {
            states
                .iter()
                .find(|r| r.try_get::<String, _>("state").ok().as_deref() == Some(state))
                .and_then(|r| r.try_get::<i64, _>("n").ok())
                .unwrap_or(0) as usize
        };
        let ingest = sqlx::query("SELECT value FROM app_settings WHERE key = $1")
            .bind(INGEST_METRICS_SETTING_KEY)
            .fetch_optional(&self.pg)
            .await
            .ok()
            .flatten()
            .and_then(|r| r.try_get::<serde_json::Value, _>("value").ok())
            .and_then(|v| serde_json::from_value::<IngestMetrics>(v).ok())
            .unwrap_or_default();
        let active_publish_lock = self.get_publish_lock(PUBLISH_LOCK_KEY_LEXICAL).await.ok().flatten();
        let se_rows = sqlx::query(
            "SELECT state, COUNT(*)::bigint AS n, \
                    COALESCE(SUM(CASE WHEN attempts > 1 THEN 1 ELSE 0 END), 0)::bigint AS retried \
             FROM bot_jobs WHERE job_kind = $1 GROUP BY state",
        )
        .bind(SIDE_EFFECT_JOB_KIND)
        .fetch_all(&self.pg)
        .await
        .unwrap_or_default();
        let se_count = |state: &str| -> usize {
            se_rows
                .iter()
                .find(|r| r.try_get::<String, _>("state").ok().as_deref() == Some(state))
                .and_then(|r| r.try_get::<i64, _>("n").ok())
                .unwrap_or(0)
                .max(0) as usize
        };
        let se_retried = se_rows
            .iter()
            .filter_map(|r| r.try_get::<i64, _>("retried").ok())
            .sum::<i64>()
            .max(0) as usize;
        let se_last_error: String = sqlx::query_scalar(
            "SELECT COALESCE((SELECT last_error FROM bot_jobs \
             WHERE job_kind = $1 AND last_error <> '' ORDER BY updated_at DESC LIMIT 1), '')",
        )
        .bind(SIDE_EFFECT_JOB_KIND)
        .fetch_one(&self.pg)
        .await
        .unwrap_or_default();
        Ok(SystemMetrics {
            adapter_health: self.list_adapter_health().await?,
            total_peers: peers as usize,
            total_documents: docs as usize,
            total_videos: videos as usize,
            queued_crawl_tasks: queued as usize,
            healthy_crawler_accounts: accounts as usize,
            active_ad_campaigns: ads as usize,
            queries_today: queries as u64,
            crawl_indexed: count_state("indexed"),
            crawl_rejected: count_state("rejected"),
            crawl_failed: count_state("failed"),
            active_publish_lock,
            ingest,
            side_effect: SideEffectMetrics {
                queued: se_count("queued"),
                processing: se_count("processing"),
                done: se_count("done"),
                failed: se_count("failed"),
                retried: se_retried,
                last_error: se_last_error,
            },
        })
    }

    // ------------------------------------------------------------------
    // Admin console: ad review
    // ------------------------------------------------------------------

    async fn list_ads_admin(&self, audit_status: Option<&str>, limit: usize) -> Result<Vec<AdCampaign>> {
        let rows = sqlx::query(concat!(
            "SELECT ",
            ad_columns!(),
            " FROM ad_campaigns WHERE ($1::text IS NULL OR audit_status = $1) ORDER BY created_at DESC LIMIT $2"
        ))
            .bind(audit_status)
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_ad).collect())
    }

    async fn get_ad_campaign(&self, id: i64) -> Result<Option<AdCampaign>> {
        let row = sqlx::query(concat!("SELECT ", ad_columns!(), " FROM ad_campaigns WHERE id = $1"))
            .bind(id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_ad))
    }

    async fn review_ad_campaign(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdCampaign>> {
        let res = sqlx::query(
            "UPDATE ad_campaigns SET audit_status = $2, review_note = $3, reviewed_at = NOW() WHERE id = $1",
        )
        .bind(id)
        .bind(if approve { "approved" } else { "rejected" })
        .bind(note)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Ok(None);
        }
        self.get_ad_campaign(id).await
    }

    async fn set_ad_active(&self, id: i64, active: bool) -> Result<Option<AdCampaign>> {
        let res = sqlx::query("UPDATE ad_campaigns SET is_active = $2 WHERE id = $1")
            .bind(id)
            .bind(active)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Ok(None);
        }
        self.get_ad_campaign(id).await
    }

    // ------------------------------------------------------------------
    // Admin console: ledger
    // ------------------------------------------------------------------

    async fn adjust_wallet(
        &self,
        tg_user_id: i64,
        balance: BalanceKind,
        delta_cents: i64,
        tx_id: &str,
        memo: &str,
    ) -> Result<WalletAccount> {
        if delta_cents == 0 {
            return Err(SousouError::Internal("adjustment amount must be non-zero".into()));
        }
        let kind = if delta_cents > 0 { "admin_credit" } else { "admin_debit" };
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let current = Self::lock_wallet(&mut tx, tg_user_id).await?;
        // M-12：先校验余额再写 ledger（以前先 insert_ledger 再校验，被拒时靠事务回滚
        // 抹掉 ledger 行；提前校验让「余额不足」不会先占住 tx_id 再回滚）。
        let available = match balance {
            BalanceKind::Ad => current.ad_balance_cents,
            BalanceKind::Earning => current.earning_balance_cents,
        };
        if available + delta_cents < 0 {
            tx.rollback().await.map_err(db_err).ok();
            return Err(SousouError::InsufficientBalance {
                required: -delta_cents,
                available,
            });
        }
        if !Self::insert_ledger(&mut tx, tx_id, tg_user_id, kind, balance, delta_cents, memo).await? {
            // Replayed request id: already applied once.
            tx.rollback().await.map_err(db_err)?;
            return self.get_wallet(tg_user_id).await;
        }
        let sql = match balance {
            // A manual ad credit is an offline top-up, so it counts as recharge.
            BalanceKind::Ad => {
                "UPDATE wallets SET ad_balance_cents = ad_balance_cents + $2, \
                 total_recharged_cents = total_recharged_cents + GREATEST($2, 0), updated_at = NOW() WHERE tg_user_id = $1"
            }
            BalanceKind::Earning => {
                "UPDATE wallets SET earning_balance_cents = earning_balance_cents + $2, updated_at = NOW() WHERE tg_user_id = $1"
            }
        };
        sqlx::query(sql)
            .bind(tg_user_id)
            .bind(delta_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        self.get_wallet(tg_user_id).await
    }

    async fn list_wallets(&self, limit: usize) -> Result<Vec<WalletAccount>> {
        let rows = sqlx::query(
            "SELECT * FROM wallets ORDER BY (ad_balance_cents + earning_balance_cents) DESC, updated_at DESC LIMIT $1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_wallet).collect())
    }

    // ------------------------------------------------------------------
    // Earning engine: referrals, unified credits, settlement inputs
    // ------------------------------------------------------------------

    async fn get_referral(&self, invitee_uid: i64) -> Result<Option<Referral>> {
        let row = sqlx::query(
            "SELECT invitee_uid, inviter_uid, grand_uid, source_bot_username, created_at FROM referrals WHERE invitee_uid = $1",
        )
        .bind(invitee_uid)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| Referral {
            invitee_uid: r.get("invitee_uid"),
            inviter_uid: r.get("inviter_uid"),
            grand_uid: r.get("grand_uid"),
            source_bot_username: r.get("source_bot_username"),
            created_at: r.get("created_at"),
        }))
    }

    async fn bind_referral(&self, referral: &Referral) -> Result<bool> {
        let res = sqlx::query(
            "INSERT INTO referrals (invitee_uid, inviter_uid, grand_uid, source_bot_username, created_at) \
             VALUES ($1,$2,$3,$4,$5) ON CONFLICT (invitee_uid) DO NOTHING",
        )
        .bind(referral.invitee_uid)
        .bind(referral.inviter_uid)
        .bind(referral.grand_uid)
        .bind(&referral.source_bot_username)
        .bind(referral.created_at)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn user_has_search_activity(&self, tg_user_id: i64) -> Result<bool> {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM search_tasks WHERE tg_user_id = $1 LIMIT 1)",
        )
        .bind(tg_user_id)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(exists)
    }

    async fn count_earning_events(&self, beneficiary_uid: i64, tx_kind: &str, source_ref: &str) -> Result<i64> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM wallet_transactions \
             WHERE tg_user_id = $1 AND tx_kind = $2 AND source_ref = $3 AND balance_kind = 'earning' AND amount_cents > 0",
        )
        .bind(beneficiary_uid)
        .bind(tx_kind)
        .bind(source_ref)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(n)
    }

    async fn credit_earning(&self, req: &EarningCreditRequest) -> Result<EarningCreditOutcome> {
        if req.amount_cents <= 0 {
            return Err(SousouError::Internal("earning amount must be positive".into()));
        }
        if req.beneficiary_uid <= 0 {
            return Err(SousouError::Internal("earning beneficiary must be positive".into()));
        }
        if req.tx_id.trim().is_empty() {
            return Err(SousouError::Internal("earning tx_id must not be empty".into()));
        }
        if !is_earning_tx_kind(&req.tx_kind) {
            return Err(SousouError::Internal(format!("unsupported earning tx_kind: {}", req.tx_kind)));
        }
        let has_caps = req.user_daily_cap_cents.is_some()
            || req.user_lifetime_cap_cents.is_some()
            || req.global_daily_cap_cents.is_some();
        if has_caps && req.earning_day.is_none() {
            return Err(SousouError::Internal("earning caps require earning_day".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        if req.global_daily_cap_cents.is_some() {
            let key = format!(
                "earning:{}:{}",
                req.tx_kind,
                req.earning_day.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
            );
            sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1)::bigint)")
                .bind(&key)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }
        let _wallet = Self::lock_wallet(&mut tx, req.beneficiary_uid).await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM wallet_transactions WHERE tx_id = $1)",
        )
        .bind(&req.tx_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        if exists {
            tx.rollback().await.map_err(db_err)?;
            return Ok(EarningCreditOutcome::Duplicate);
        }
        if let Some(cap) = req.user_daily_cap_cents {
            let spent: i64 = sqlx::query_scalar(
                "SELECT COALESCE(SUM(amount_cents), 0)::bigint FROM wallet_transactions \
                 WHERE tg_user_id = $1 AND tx_kind = $2 AND balance_kind = 'earning' \
                   AND amount_cents > 0 AND earning_day = $3::date",
            )
            .bind(req.beneficiary_uid)
            .bind(&req.tx_kind)
            .bind(req.earning_day.unwrap())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if spent.saturating_add(req.amount_cents) > cap {
                tx.rollback().await.map_err(db_err)?;
                return Ok(EarningCreditOutcome::Capped);
            }
        }
        if let Some(cap) = req.user_lifetime_cap_cents {
            let spent: i64 = sqlx::query_scalar(
                "SELECT COALESCE(SUM(amount_cents), 0)::bigint FROM wallet_transactions \
                 WHERE tg_user_id = $1 AND tx_kind = $2 AND balance_kind = 'earning' AND amount_cents > 0",
            )
            .bind(req.beneficiary_uid)
            .bind(&req.tx_kind)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if spent.saturating_add(req.amount_cents) > cap {
                tx.rollback().await.map_err(db_err)?;
                return Ok(EarningCreditOutcome::Capped);
            }
        }
        if let Some(cap) = req.global_daily_cap_cents {
            let spent: i64 = sqlx::query_scalar(
                "SELECT COALESCE(SUM(amount_cents), 0)::bigint FROM wallet_transactions \
                 WHERE tx_kind = $1 AND balance_kind = 'earning' AND amount_cents > 0 \
                   AND earning_day = $2::date",
            )
            .bind(&req.tx_kind)
            .bind(req.earning_day.unwrap())
            .fetch_one(&mut *tx)
            .await
            .map_err(db_err)?;
            if spent.saturating_add(req.amount_cents) > cap {
                tx.rollback().await.map_err(db_err)?;
                return Ok(EarningCreditOutcome::Capped);
            }
        }
        let fresh = Self::insert_ledger_src(
            &mut tx,
            &req.tx_id,
            req.beneficiary_uid,
            &req.tx_kind,
            BalanceKind::Earning,
            req.amount_cents,
            &req.memo,
            &req.source_ref,
            req.earning_day,
        )
        .await?;
        if !fresh {
            tx.rollback().await.map_err(db_err)?;
            return Ok(EarningCreditOutcome::Duplicate);
        }
        sqlx::query(
            "UPDATE wallets SET earning_balance_cents = earning_balance_cents + $2, \
             total_earned_cents = total_earned_cents + $2, updated_at = NOW() WHERE tg_user_id = $1",
        )
        .bind(req.beneficiary_uid)
        .bind(req.amount_cents)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(EarningCreditOutcome::Credited)
    }

    async fn sum_earning_by_kind(&self, beneficiary_uid: i64) -> Result<HashMap<String, i64>> {
        let rows = sqlx::query(
            "SELECT tx_kind, COALESCE(SUM(amount_cents), 0)::bigint AS total FROM wallet_transactions \
             WHERE tg_user_id = $1 AND balance_kind = 'earning' GROUP BY tx_kind",
        )
        .bind(beneficiary_uid)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(|r| (r.get("tx_kind"), r.get("total"))).collect())
    }

    async fn list_pending_invite_rewards(&self, valid_within_days: i64) -> Result<Vec<InviteRewardCandidate>> {
        let rows = sqlx::query(
            "SELECT r.invitee_uid, r.inviter_uid AS beneficiary_uid, 1 AS level \
             FROM referrals r \
             WHERE r.inviter_uid > 0 AND r.inviter_uid <> r.invitee_uid \
               AND EXISTS (SELECT 1 FROM search_tasks t WHERE t.tg_user_id = r.invitee_uid \
                           AND t.status = 'done' AND t.result_count > 0 AND btrim(t.keyword) <> '' \
                           AND t.entry_kind IN ('bot_private', 'own_search_group', 'miniapp') \
                           AND t.created_at >= r.created_at \
                           AND t.created_at <= r.created_at + make_interval(days => $1::int)) \
               AND NOT EXISTS (SELECT 1 FROM wallet_transactions w \
                               WHERE w.tx_id = 'invite:l1:' || r.inviter_uid::text || ':' || r.invitee_uid::text) \
             UNION ALL \
             SELECT r.invitee_uid, r.grand_uid AS beneficiary_uid, 2 AS level \
             FROM referrals r \
             WHERE r.grand_uid IS NOT NULL AND r.grand_uid > 0 \
               AND r.grand_uid <> r.invitee_uid AND r.grand_uid <> r.inviter_uid \
               AND EXISTS (SELECT 1 FROM search_tasks t WHERE t.tg_user_id = r.invitee_uid \
                           AND t.status = 'done' AND t.result_count > 0 AND btrim(t.keyword) <> '' \
                           AND t.entry_kind IN ('bot_private', 'own_search_group', 'miniapp') \
                           AND t.created_at >= r.created_at \
                           AND t.created_at <= r.created_at + make_interval(days => $1::int)) \
               AND NOT EXISTS (SELECT 1 FROM wallet_transactions w \
                               WHERE w.tx_id = 'invite:l2:' || r.grand_uid::text || ':' || r.invitee_uid::text) \
             ORDER BY 3, 2, 1",
        )
        .bind(valid_within_days.clamp(1, 90) as i32)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| InviteRewardCandidate {
                invitee_uid: r.get("invitee_uid"),
                beneficiary_uid: r.get("beneficiary_uid"),
                level: r.get("level"),
            })
            .collect())
    }

    async fn list_search_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<SearchRewardCandidate>> {
        let rows = sqlx::query(
            "SELECT r.invitee_uid, r.inviter_uid, r.grand_uid, COUNT(t.id)::bigint AS valid_searches \
             FROM referrals r \
             JOIN search_tasks t ON t.tg_user_id = r.invitee_uid \
             WHERE t.status = 'done' AND t.result_count > 0 AND btrim(t.keyword) <> '' \
               AND t.entry_kind IN ('bot_private', 'own_search_group', 'miniapp') \
               AND t.created_at >= r.created_at AND t.created_at >= $1 AND t.created_at < $2 \
             GROUP BY r.invitee_uid, r.inviter_uid, r.grand_uid \
             HAVING COUNT(t.id) > 0",
        )
        .bind(start)
        .bind(end)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| SearchRewardCandidate {
                invitee_uid: r.get("invitee_uid"),
                inviter_uid: r.get("inviter_uid"),
                grand_uid: r.get("grand_uid"),
                valid_searches: r.get("valid_searches"),
            })
            .collect())
    }

    async fn list_group_uv_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<GroupUvRewardCandidate>> {
        let rows = sqlx::query(
            "SELECT g.chat_id AS group_id, g.owner_tg_uid, COUNT(DISTINCT t.tg_user_id)::bigint AS unique_searchers \
             FROM group_settings g \
             JOIN search_tasks t ON t.source_group_id = g.chat_id \
             WHERE g.owner_tg_uid > 0 \
               AND t.entry_kind = 'own_search_group' \
               AND t.tg_user_id IS NOT NULL AND t.tg_user_id > 0 AND t.tg_user_id <> g.owner_tg_uid \
               AND t.status = 'done' AND t.result_count > 0 AND btrim(t.keyword) <> '' \
               AND t.created_at >= $1 AND t.created_at < $2 \
             GROUP BY g.chat_id, g.owner_tg_uid",
        )
        .bind(start)
        .bind(end)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| GroupUvRewardCandidate {
                group_id: r.get("group_id"),
                owner_tg_uid: r.get("owner_tg_uid"),
                unique_searchers: r.get("unique_searchers"),
            })
            .collect())
    }

    async fn list_search_users(&self, limit: usize) -> Result<Vec<(i64, i64, DateTime<Utc>)>> {
        let rows = sqlx::query(
            r#"
            SELECT tg_user_id AS uid, COUNT(*) AS c, MAX(created_at) AS last_at
            FROM search_logs
            WHERE tg_user_id IS NOT NULL
            GROUP BY 1
            ORDER BY last_at DESC, c DESC
            LIMIT $1
            "#,
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| (r.get("uid"), r.get("c"), r.get("last_at")))
            .collect())
    }

    async fn list_user_channels(&self) -> Result<HashMap<i64, String>> {
        let rows = sqlx::query(
            r#"
            SELECT DISTINCT ON (tg_user_id) tg_user_id, bot_username
            FROM (
                SELECT tg_user_id, bot_username, created_at
                FROM search_tasks
                WHERE tg_user_id IS NOT NULL AND bot_username <> ''
                UNION ALL
                SELECT tg_user_id, bot_username, created_at
                FROM search_logs
                WHERE tg_user_id IS NOT NULL AND bot_username <> ''
                UNION ALL
                SELECT submitted_by AS tg_user_id, source_bot_username AS bot_username,
                       COALESCE(updated_at, created_at) AS created_at
                FROM admission_reviews
                WHERE submitted_by > 0 AND source_bot_username <> ''
            ) t
            ORDER BY tg_user_id, created_at DESC
            "#,
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        let mut out = HashMap::new();
        for r in rows {
            let uid: i64 = r.try_get("tg_user_id").map_err(db_err)?;
            let bot: String = r.try_get("bot_username").unwrap_or_default();
            if !bot.is_empty() {
                out.insert(uid, bot);
            }
        }
        Ok(out)
    }

    async fn list_user_bans(&self) -> Result<Vec<UserBan>> {
        let rows = sqlx::query(
            "SELECT tg_user_id, active, reason, banned_by, banned_at, updated_at              FROM user_bans ORDER BY updated_at DESC",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_user_ban).collect())
    }

    async fn get_user_ban(&self, tg_user_id: i64) -> Result<Option<UserBan>> {
        let row = sqlx::query(
            "SELECT tg_user_id, active, reason, banned_by, banned_at, updated_at FROM user_bans WHERE tg_user_id = $1 AND active = TRUE",
        )
        .bind(tg_user_id)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_user_ban))
    }

    async fn upsert_user_ban(&self, ban: &UserBan) -> Result<UserBan> {
        let row = sqlx::query(
            r#"
            INSERT INTO user_bans (tg_user_id, active, reason, banned_by, banned_at, updated_at)
            VALUES ($1, $2, $3, $4, NOW(), NOW())
            ON CONFLICT (tg_user_id) DO UPDATE SET
                active = EXCLUDED.active,
                reason = EXCLUDED.reason,
                banned_by = EXCLUDED.banned_by,
                banned_at = CASE WHEN EXCLUDED.active AND NOT user_bans.active THEN NOW() ELSE user_bans.banned_at END,
                updated_at = NOW()
            RETURNING tg_user_id, active, reason, banned_by, banned_at, updated_at
            "#,
        )
        .bind(ban.tg_user_id)
        .bind(ban.active)
        .bind(&ban.reason)
        .bind(&ban.banned_by)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_user_ban(&row))
    }

    async fn list_wallet_transactions(&self, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WalletTransaction>> {
        let rows = sqlx::query(
            "SELECT tx_id, tg_user_id, tx_kind, amount_cents, balance_kind, memo, source_ref, earning_day, created_at FROM wallet_transactions \
             WHERE ($1::bigint IS NULL OR tg_user_id = $1) ORDER BY created_at DESC LIMIT $2",
        )
        .bind(tg_user_id)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| WalletTransaction {
                tx_id: r.get("tx_id"),
                tg_user_id: r.get("tg_user_id"),
                tx_kind: r.get("tx_kind"),
                amount_cents: r.get("amount_cents"),
                balance_kind: r.get("balance_kind"),
                memo: r.get("memo"),
                source_ref: r.get("source_ref"),
                earning_day: r.get("earning_day"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    async fn finance_summary(&self) -> Result<FinanceSummary> {
        let row = sqlx::query(
            r#"
            SELECT
                (SELECT COALESCE(SUM(ad_balance_cents), 0)::bigint FROM wallets) AS ad_bal,
                (SELECT COALESCE(SUM(earning_balance_cents), 0)::bigint FROM wallets) AS earn_bal,
                (SELECT COALESCE(SUM(total_recharged_cents), 0)::bigint FROM wallets) AS recharged,
                (SELECT COALESCE(SUM(-amount_cents), 0)::bigint FROM wallet_transactions
                    WHERE tx_kind = 'ad_spend' AND created_at >= (NOW() AT TIME ZONE 'Asia/Shanghai')::date) AS spend_today,
                (SELECT COUNT(*) FROM withdrawal_requests WHERE status = 'pending') AS wd_count,
                (SELECT COALESCE(SUM(amount_cents), 0)::bigint FROM withdrawal_requests WHERE status = 'pending') AS wd_cents,
                (SELECT COUNT(*) FROM ad_orders WHERE status = 'pending_review') AS ads_pending,
                (SELECT COUNT(*) FROM ad_orders WHERE status = 'dispatching') AS ads_dispatching,
                (SELECT COUNT(*) FROM ad_orders WHERE status = 'delivery_issue') AS ads_delivery_issues,
                (SELECT COUNT(*) FROM content_reports WHERE status = 'open') AS reports_open,
                (SELECT COUNT(*) FROM admission_reviews WHERE flow_status IN ('pending_review','pending_rating')) AS peers_pending
            "#,
        )
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(FinanceSummary {
            total_ad_balance_cents: row.get("ad_bal"),
            total_earning_balance_cents: row.get("earn_bal"),
            total_recharged_cents: row.get("recharged"),
            ad_spend_today_cents: row.get("spend_today"),
            pending_withdrawals: row.get("wd_count"),
            pending_withdrawal_cents: row.get("wd_cents"),
            pending_ad_reviews: row.get("ads_pending"),
            pending_ad_dispatch: row.get("ads_dispatching"),
            ad_delivery_issues: row.get("ads_delivery_issues"),
            open_reports: row.get("reports_open"),
            pending_peer_reviews: row.get("peers_pending"),
        })
    }

    // ------------------------------------------------------------------
    // Withdrawals
    // ------------------------------------------------------------------

    async fn create_withdrawal(
        &self,
        tg_user_id: i64,
        amount_cents: i64,
        chain: &str,
        address: &str,
    ) -> Result<WithdrawalRequest> {
        if amount_cents <= 0 {
            return Err(SousouError::Internal("withdrawal amount must be positive".into()));
        }
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let wallet = Self::lock_wallet(&mut tx, tg_user_id).await?;
        if wallet.earning_balance_cents < amount_cents {
            return Err(SousouError::InsufficientBalance {
                required: amount_cents,
                available: wallet.earning_balance_cents,
            });
        }
        sqlx::query("UPDATE wallets SET earning_balance_cents = earning_balance_cents - $2, updated_at = NOW() WHERE tg_user_id = $1")
            .bind(tg_user_id)
            .bind(amount_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        let row = sqlx::query(
            "INSERT INTO withdrawal_requests (tg_user_id, amount_cents, chain, address) VALUES ($1,$2,$3,$4) RETURNING *",
        )
        .bind(tg_user_id)
        .bind(amount_cents)
        .bind(chain)
        .bind(address)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let req = Self::row_to_withdrawal(&row);
        Self::insert_ledger(
            &mut tx,
            &format!("withdraw:{}", req.id),
            tg_user_id,
            "withdraw_request",
            BalanceKind::Earning,
            -amount_cents,
            &format!("withdrawal #{} to {} {}", req.id, chain, address),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(req)
    }

    async fn list_withdrawals(&self, status: Option<&str>, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WithdrawalRequest>> {
        let rows = sqlx::query(
            "SELECT * FROM withdrawal_requests WHERE ($1::text IS NULL OR status = $1) AND ($2::bigint IS NULL OR tg_user_id = $2) \
             ORDER BY CASE WHEN status = 'pending' THEN 0 ELSE 1 END, created_at DESC, id DESC LIMIT $3",
        )
        .bind(status)
        .bind(tg_user_id)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_withdrawal).collect())
    }

    async fn complete_withdrawal(&self, id: i64, payout_tx_hash: &str) -> Result<WithdrawalRequest> {
        let row = sqlx::query(
            "UPDATE withdrawal_requests SET status = 'paid', payout_tx_hash = $2, processed_at = NOW() \
             WHERE id = $1 AND status = 'pending' RETURNING *",
        )
        .bind(id)
        .bind(payout_tx_hash)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        row.as_ref()
            .map(Self::row_to_withdrawal)
            .ok_or_else(|| SousouError::NotFound(format!("pending withdrawal #{id}")))
    }

    async fn reject_withdrawal(&self, id: i64, reason: &str) -> Result<WithdrawalRequest> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let row = sqlx::query(
            "UPDATE withdrawal_requests SET status = 'rejected', reject_reason = $2, processed_at = NOW() \
             WHERE id = $1 AND status = 'pending' RETURNING *",
        )
        .bind(id)
        .bind(reason)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?;
        let Some(row) = row else {
            return Err(SousouError::NotFound(format!("pending withdrawal #{id}")));
        };
        let req = Self::row_to_withdrawal(&row);
        Self::lock_wallet(&mut tx, req.tg_user_id).await?;
        sqlx::query("UPDATE wallets SET earning_balance_cents = earning_balance_cents + $2, updated_at = NOW() WHERE tg_user_id = $1")
            .bind(req.tg_user_id)
            .bind(req.amount_cents)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        Self::insert_ledger(
            &mut tx,
            &format!("withdraw_refund:{id}"),
            req.tg_user_id,
            "withdraw_refund",
            BalanceKind::Earning,
            req.amount_cents,
            &format!("withdrawal #{id} rejected: {reason}"),
        )
        .await?;
        tx.commit().await.map_err(db_err)?;
        Ok(req)
    }

    // ------------------------------------------------------------------
    // Moderation
    // ------------------------------------------------------------------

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

    // ------------------------------------------------------------------
    // Settings, audit, analytics
    // ------------------------------------------------------------------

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

    async fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let row = sqlx::query("SELECT value FROM app_settings WHERE key = $1")
            .bind(key)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.map(|r| r.get("value")))
    }

    async fn upsert_bot_instance(&self, instance: &BotInstance) -> Result<BotInstance> {
        let drift = serde_json::json!(instance.profile_drift);
        let row = sqlx::query(
            r#"
            INSERT INTO bot_instances
                (bot_username, bot_id, owner_tg_uid, bot_name, token_cipher, token_masked,
                 profile_mode, companion_bot_username, parent_bot_username, is_active, profile_aligned, profile_drift,
                 revenue_enabled, last_profile_check_at, created_at, last_seen_at, total_queries, updated_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,NOW())
            ON CONFLICT (bot_username) DO UPDATE SET
                bot_id = EXCLUDED.bot_id,
                owner_tg_uid = EXCLUDED.owner_tg_uid,
                bot_name = EXCLUDED.bot_name,
                token_cipher = EXCLUDED.token_cipher,
                token_masked = EXCLUDED.token_masked,
                profile_mode = EXCLUDED.profile_mode,
                companion_bot_username = EXCLUDED.companion_bot_username,
                parent_bot_username = EXCLUDED.parent_bot_username,
                is_active = EXCLUDED.is_active,
                profile_aligned = EXCLUDED.profile_aligned,
                profile_drift = EXCLUDED.profile_drift,
                revenue_enabled = EXCLUDED.revenue_enabled,
                last_profile_check_at = EXCLUDED.last_profile_check_at,
                last_seen_at = EXCLUDED.last_seen_at,
                updated_at = NOW()
            RETURNING *
            "#,
        )
        .bind(&instance.bot_username)
        .bind(instance.bot_id)
        .bind(instance.owner_tg_uid)
        .bind(&instance.bot_name)
        .bind(&instance.token_cipher)
        .bind(&instance.token_masked)
        .bind(instance.profile_mode.as_str())
        .bind(&instance.companion_bot_username)
        .bind(&instance.parent_bot_username)
        .bind(instance.is_active)
        .bind(instance.profile_aligned)
        .bind(&drift)
        .bind(instance.revenue_enabled)
        .bind(instance.last_profile_check_at)
        .bind(instance.created_at)
        .bind(instance.last_seen_at)
        .bind(instance.total_queries)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_bot_instance(&row))
    }

    async fn get_bot_instance(&self, bot_username: &str) -> Result<Option<BotInstance>> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let row = sqlx::query(
            "SELECT * FROM bot_instances WHERE LOWER(bot_username) = LOWER($1) LIMIT 1",
        )
        .bind(cleaned)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_bot_instance))
    }

    async fn get_bot_instance_by_bot_id(&self, bot_id: i64) -> Result<Option<BotInstance>> {
        let row = sqlx::query("SELECT * FROM bot_instances WHERE bot_id = $1 LIMIT 1")
            .bind(bot_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_bot_instance))
    }

    async fn list_bot_instances(&self) -> Result<Vec<BotInstance>> {
        let rows = sqlx::query(
            "SELECT * FROM bot_instances ORDER BY created_at DESC, bot_username ASC",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_bot_instance).collect())
    }

    async fn delete_bot_instance(&self, bot_username: &str) -> Result<bool> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let result = sqlx::query(
            "DELETE FROM bot_instances WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(cleaned)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        // 0066：实例没了，它的 `bot_menu_bindings` 行也一起清（memory 侧同语义）。
        sqlx::query("DELETE FROM bot_menu_bindings WHERE LOWER(bot_username) = LOWER($1)")
            .bind(cleaned)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn set_bot_instance_active(&self, bot_username: &str, active: bool) -> Result<bool> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let result = sqlx::query(
            "UPDATE bot_instances SET is_active = $2, updated_at = NOW() \
             WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(cleaned)
        .bind(active)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn set_bot_instance_profile_state(
        &self,
        bot_username: &str,
        aligned: bool,
        drift: &[String],
        revenue_enabled: bool,
    ) -> Result<bool> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let drift_json = serde_json::json!(drift);
        let result = sqlx::query(
            "UPDATE bot_instances SET profile_aligned = $2, profile_drift = $3, \
             revenue_enabled = $4, last_profile_check_at = NOW(), updated_at = NOW() \
             WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(cleaned)
        .bind(aligned)
        .bind(&drift_json)
        .bind(revenue_enabled)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn bot_active_user_counts(&self, days: i32) -> Result<HashMap<String, i64>> {
        let rows = sqlx::query(
            r#"
            SELECT LOWER(bot_username) AS bot_username,
                   COUNT(DISTINCT tg_user_id)::bigint AS active_users
            FROM search_tasks
            WHERE tg_user_id IS NOT NULL
              AND bot_username <> ''
              AND created_at >= NOW() - ($1::int * INTERVAL '1 day')
            GROUP BY LOWER(bot_username)
            "#,
        )
        .bind(days.max(1))
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| (r.get::<String, _>("bot_username"), r.get::<i64, _>("active_users")))
            .collect())
    }

    async fn bot_last_activity_times(&self) -> Result<HashMap<String, DateTime<Utc>>> {
        let rows = sqlx::query(
            r#"
            SELECT LOWER(bot_username) AS bot_username, MAX(created_at) AS last_at
            FROM search_tasks
            WHERE bot_username <> ''
            GROUP BY LOWER(bot_username)
            "#,
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .filter_map(|r| {
                let bot: String = r.get("bot_username");
                let at: Option<DateTime<Utc>> = r.try_get("last_at").ok().flatten();
                at.map(|t| (bot, t))
            })
            .collect())
    }

    async fn touch_bot_instance_last_seen(&self, bot_username: &str) -> Result<bool> {
        let cleaned = bot_username.trim().trim_start_matches('@');
        let result = sqlx::query(
            "UPDATE bot_instances SET last_seen_at = NOW() WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(cleaned)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn bot_daily_growth(&self, bot_username: &str, days: i32) -> Result<Vec<BotDailyGrowth>> {
        let bot = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let days = days.clamp(1, 90);
        let today = sousou_core::earning::beijing_day(Utc::now());
        let mut out: Vec<BotDailyGrowth> = (0..days)
            .rev()
            .map(|i| BotDailyGrowth {
                day: (today - chrono::Duration::days(i as i64)).format("%Y-%m-%d").to_string(),
                ..Default::default()
            })
            .collect();
        let index: HashMap<String, usize> = out
            .iter()
            .enumerate()
            .map(|(i, g)| (g.day.clone(), i))
            .collect();
        let task_rows = sqlx::query(
            r#"
            SELECT to_char((created_at AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   COUNT(*)::bigint AS tasks,
                   COUNT(DISTINCT tg_user_id)::bigint AS users
            FROM search_tasks
            WHERE LOWER(bot_username) = $1
              AND created_at >= (date_trunc('day', NOW() AT TIME ZONE 'Asia/Shanghai') - ($2::int - 1) * INTERVAL '1 day') AT TIME ZONE 'Asia/Shanghai'
            GROUP BY 1
            "#,
        )
        .bind(&bot)
        .bind(days)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        for r in task_rows {
            let day: String = r.get("day");
            if let Some(&i) = index.get(&day) {
                out[i].search_tasks = r.get::<i64, _>("tasks");
                out[i].active_users = r.get::<i64, _>("users");
            }
        }
        let event_rows = sqlx::query(
            r#"
            SELECT to_char((COALESCE(occurred_at, received_at) AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   -- 原始每日事件计数，不计算 CTR；点击类事件合并展示为 click + ad_click。
                   COUNT(*) FILTER (WHERE event_type = 'impression')::bigint AS impressions,
                   COUNT(*) FILTER (WHERE event_type IN ('click', 'ad_click'))::bigint AS clicks
            FROM traffic_events
            WHERE LOWER(bot_username) = $1
              AND COALESCE(occurred_at, received_at) >= (date_trunc('day', NOW() AT TIME ZONE 'Asia/Shanghai') - ($2::int - 1) * INTERVAL '1 day') AT TIME ZONE 'Asia/Shanghai'
            GROUP BY 1
            "#,
        )
        .bind(&bot)
        .bind(days)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        for r in event_rows {
            let day: String = r.get("day");
            if let Some(&i) = index.get(&day) {
                out[i].impressions = r.get::<i64, _>("impressions");
                out[i].clicks = r.get::<i64, _>("clicks");
            }
        }
        Ok(out)
    }

    async fn list_digest_subscribers(&self) -> Result<Vec<i64>> {
        let rows: Vec<(i64,)> = sqlx::query_as(
            "SELECT tg_user_id FROM user_preferences WHERE digest_subscribed = TRUE ORDER BY tg_user_id",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn list_recent_search_tasks(&self, limit: usize) -> Result<Vec<SearchTask>> {
        let rows = sqlx::query("SELECT * FROM search_tasks ORDER BY id DESC LIMIT $1")
            .bind(limit.clamp(1, 100_000) as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_search_task).collect())
    }

    async fn list_traffic_events_since(&self, since: DateTime<Utc>, limit: usize) -> Result<Vec<TrafficEvent>> {
        let rows = sqlx::query(
            r#"
            SELECT * FROM traffic_events
            WHERE COALESCE(occurred_at, received_at) >= $1
            ORDER BY id ASC
            LIMIT $2
            "#,
        )
        .bind(since)
        .bind(limit.clamp(1, 100_000) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_traffic_event).collect())
    }

    async fn put_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        sqlx::query(
            "INSERT INTO app_settings (key, value) VALUES ($1, $2) \
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = NOW()",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_categories(&self, vertical: Option<&str>) -> Result<Vec<Category>> {
        let rows = sqlx::query(
            "SELECT * FROM categories WHERE ($1::text IS NULL OR vertical = $1) ORDER BY sort, id",
        )
        .bind(vertical)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_category).collect())
    }

    async fn upsert_category(&self, category: &Category) -> Result<Category> {
        let vertical = if category.vertical.is_empty() { "generic" } else { category.vertical.as_str() };
        let row = sqlx::query(
            "INSERT INTO categories (slug, name, parent_id, vertical, sort, enabled) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (slug) DO UPDATE SET name = EXCLUDED.name, parent_id = EXCLUDED.parent_id, \
                 vertical = EXCLUDED.vertical, sort = EXCLUDED.sort, enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(&category.slug)
        .bind(&category.name)
        .bind(category.parent_id)
        .bind(vertical)
        .bind(category.sort)
        .bind(category.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_category(&row))
    }

    async fn list_hot_categories(&self) -> Result<Vec<HotCategory>> {
        let rows = sqlx::query("SELECT * FROM hot_categories ORDER BY sort, id")
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_hot_category).collect())
    }

    async fn upsert_hot_category(&self, category: &HotCategory) -> Result<HotCategory> {
        let keywords = serde_json::Value::Array(
            category
                .keywords
                .iter()
                .map(|k| serde_json::Value::String(k.clone()))
                .collect(),
        );
        let row = sqlx::query("INSERT INTO hot_categories (slug, emoji, name, keywords, sort, enabled) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (slug) DO UPDATE SET emoji = EXCLUDED.emoji, name = EXCLUDED.name, keywords = EXCLUDED.keywords, sort = EXCLUDED.sort, enabled = EXCLUDED.enabled, updated_at = NOW() RETURNING *")
        .bind(&category.slug)
        .bind(&category.emoji)
        .bind(&category.name)
        .bind(keywords)
        .bind(category.sort)
        .bind(category.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_hot_category(&row))
    }

    async fn reorder_hot_categories(&self, slugs: &[String]) -> Result<usize> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut updated = 0usize;
        for (i, slug) in slugs.iter().enumerate() {
            let res = sqlx::query("UPDATE hot_categories SET sort = $1, updated_at = NOW() WHERE slug = $2")
                .bind(((i + 1) * 10) as i32)
                .bind(slug)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            updated += res.rows_affected() as usize;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(updated)
    }

    async fn delete_hot_category(&self, slug: &str) -> Result<bool> {
        // hot_keyword_meta.category_id 是 ON DELETE SET NULL，删除后不残留引用。
        let res = sqlx::query("DELETE FROM hot_categories WHERE slug = $1")
            .bind(slug)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn list_hot_keyword_meta(&self, limit: usize) -> Result<Vec<HotKeywordMeta>> {
        let rows = sqlx::query("SELECT * FROM hot_keyword_meta ORDER BY CASE WHEN sort > 0 THEN sort ELSE 2147483647 END, keyword LIMIT $1")
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_hot_keyword_meta).collect())
    }

    async fn reorder_hot_keywords(&self, keywords: &[String]) -> Result<usize> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut updated = 0usize;
        for (i, kw) in keywords.iter().enumerate() {
            let res = sqlx::query("UPDATE hot_keyword_meta SET sort = $1, updated_at = NOW() WHERE keyword = $2")
                .bind(((i + 1) * 10) as i32)
                .bind(kw.to_lowercase())
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            updated += res.rows_affected() as usize;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(updated)
    }

    async fn upsert_hot_keyword_meta(&self, meta: &HotKeywordMeta) -> Result<HotKeywordMeta> {
        let keyword = meta.keyword.to_lowercase();
        let row = sqlx::query("INSERT INTO hot_keyword_meta (keyword, category_id, enabled, sort) VALUES ($1, $2, $3, $4) ON CONFLICT (keyword) DO UPDATE SET category_id = EXCLUDED.category_id, enabled = EXCLUDED.enabled, sort = EXCLUDED.sort, updated_at = NOW() RETURNING *")
        .bind(&keyword)
        .bind(meta.category_id)
        .bind(meta.enabled)
        .bind(meta.sort)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_hot_keyword_meta(&row))
    }

    async fn list_facets(&self, vertical: Option<&str>) -> Result<Vec<Facet>> {
        let rows = sqlx::query(
            "SELECT * FROM facets WHERE ($1::text IS NULL OR vertical = $1) ORDER BY sort, id",
        )
        .bind(vertical)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_facet).collect())
    }

    async fn upsert_facet(&self, facet: &Facet) -> Result<Facet> {
        let row = sqlx::query(
            "INSERT INTO facets (vertical, key, code, label, sort, enabled) VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (vertical, key, code) DO UPDATE SET label = EXCLUDED.label, sort = EXCLUDED.sort, \
                 enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(&facet.vertical)
        .bind(&facet.key)
        .bind(&facet.code)
        .bind(&facet.label)
        .bind(facet.sort)
        .bind(facet.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_facet(&row))
    }

    async fn list_quick_filters(&self, vertical: Option<&str>) -> Result<Vec<QuickFilter>> {
        let rows = sqlx::query(
            "SELECT * FROM quick_filters WHERE ($1::text IS NULL OR vertical = $1) ORDER BY sort, id",
        )
        .bind(vertical)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_quick_filter).collect())
    }

    async fn upsert_quick_filter(&self, filter: &QuickFilter) -> Result<QuickFilter> {
        let row = sqlx::query(
            "INSERT INTO quick_filters (vertical, facet_key, code, label, sort, enabled) VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (vertical, facet_key, code) DO UPDATE SET label = EXCLUDED.label, sort = EXCLUDED.sort, \
                 enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(&filter.vertical)
        .bind(&filter.facet_key)
        .bind(&filter.code)
        .bind(&filter.label)
        .bind(filter.sort)
        .bind(filter.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_quick_filter(&row))
    }

    async fn find_keyword(&self, title: &str) -> Result<Option<Keyword>> {
        let row = sqlx::query("SELECT * FROM keywords WHERE lower(title) = lower($1) LIMIT 1")
            .bind(title.trim())
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_keyword))
    }

    async fn upsert_keyword(&self, title: &str, money_cents: i64, enabled: bool) -> Result<Keyword> {
        let row = sqlx::query(
            "INSERT INTO keywords (title, money_cents, enabled) VALUES ($1, $2, $3) \
             ON CONFLICT ((lower(title))) DO UPDATE SET money_cents = EXCLUDED.money_cents, enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(title.trim())
        .bind(money_cents)
        .bind(enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_keyword(&row))
    }

    async fn list_keywords(&self, limit: usize) -> Result<Vec<Keyword>> {
        let rows = sqlx::query("SELECT * FROM keywords ORDER BY sea DESC, id LIMIT $1")
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_keyword).collect())
    }

    async fn bump_keyword_search(&self, title: &str) -> Result<()> {
        sqlx::query("UPDATE keywords SET sea = sea + 1, updated_at = NOW() WHERE lower(title) = lower($1)")
            .bind(title.trim())
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn list_keyword_targets(&self, keyword_title: &str) -> Result<Vec<KeywordTarget>> {
        let rows = sqlx::query(
            "SELECT t.* FROM keyword_targets t JOIN keywords k ON k.id = t.keyword_id \
             WHERE lower(k.title) = lower($1) \
             ORDER BY (t.paid_until IS NOT NULL AND t.paid_until > NOW()) DESC, t.sort DESC, t.id",
        )
        .bind(keyword_title.trim())
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_keyword_target).collect())
    }

    async fn upsert_keyword_target(
        &self,
        keyword_id: i64,
        peer_id: i64,
        sort: i32,
        paid_until: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<KeywordTarget> {
        let row = sqlx::query(
            "INSERT INTO keyword_targets (keyword_id, peer_id, sort, paid_until) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (keyword_id, peer_id) DO UPDATE SET sort = EXCLUDED.sort, paid_until = EXCLUDED.paid_until, updated_at = NOW() \
             RETURNING *",
        )
        .bind(keyword_id)
        .bind(peer_id)
        .bind(sort)
        .bind(paid_until)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_keyword_target(&row))
    }

    async fn delete_keyword_target(&self, id: i64) -> Result<bool> {
        let res = sqlx::query("DELETE FROM keyword_targets WHERE id = $1")
            .bind(id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn record_discovery_link(&self, link: &DiscoveryLink) -> Result<bool> {
        let inserted = sqlx::query(
            "INSERT INTO discovery_links (keyword, source, provider, username, title, member_count, kind) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (keyword, source, username) DO NOTHING",
        )
        .bind(&link.keyword)
        .bind(link.source.code())
        .bind(&link.provider)
        .bind(&link.username)
        .bind(&link.title)
        .bind(link.member_count)
        .bind(if link.kind.is_empty() { "channel" } else { link.kind.as_str() })
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        if inserted.rows_affected() > 0 {
            return Ok(true);
        }
        sqlx::query(
            "UPDATE discovery_links SET provider = $3, title = $5, member_count = $6, kind = $7, discovered_at = NOW(), updated_at = NOW() \
             WHERE keyword = $1 AND source = $2 AND username = $4",
        )
        .bind(&link.keyword)
        .bind(link.source.code())
        .bind(&link.provider)
        .bind(&link.username)
        .bind(&link.title)
        .bind(link.member_count)
        .bind(if link.kind.is_empty() { "channel" } else { link.kind.as_str() })
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(false)
    }

    async fn list_discovery_links(&self, state: Option<&str>, limit: usize) -> Result<Vec<DiscoveryLink>> {
        let rows = sqlx::query(
            "SELECT * FROM discovery_links WHERE ($1::text IS NULL OR harvest_state = $1) \
             ORDER BY id DESC LIMIT $2",
        )
        .bind(state)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_discovery_link).collect())
    }

    async fn queue_pending_discovery_links(&self, limit: usize) -> Result<Vec<DiscoveryLink>> {
        let rows = sqlx::query(
            "UPDATE discovery_links SET harvest_state = 'queued', updated_at = NOW() \
             WHERE id IN (SELECT id FROM discovery_links WHERE harvest_state = 'pending' ORDER BY id LIMIT $1) \
             RETURNING *",
        )
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_discovery_link).collect())
    }

    async fn upsert_collector_node(&self, node_id: &str, capabilities: &[String]) -> Result<CollectorNode> {
        let row = sqlx::query(
            "INSERT INTO collector_nodes (node_id, capabilities) VALUES ($1, $2) \
             ON CONFLICT (node_id) DO UPDATE SET capabilities = EXCLUDED.capabilities, last_heartbeat = NOW() \
             RETURNING *",
        )
        .bind(node_id)
        .bind(capabilities)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_collector_node(&row))
    }

    async fn list_collector_nodes(&self, limit: usize) -> Result<Vec<CollectorNode>> {
        let rows = sqlx::query("SELECT * FROM collector_nodes ORDER BY last_heartbeat DESC LIMIT $1")
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_collector_node).collect())
    }

    async fn claim_crawl_task_for_node(&self, node_id: &str, lease_secs: i64) -> Result<Option<(TaskLease, CrawlTask)>> {
        let row = sqlx::query(
            "UPDATE crawl_submissions \
             SET state = 'processing', owner_node = $1, \
                 lease_until = NOW() + ($2 || ' seconds')::interval, \
                 attempts = attempts + 1, processed_at = NOW() \
             WHERE id = ( \
                 SELECT id FROM crawl_submissions \
                 WHERE state = 'queued' \
                    OR (state = 'processing' AND lease_until IS NOT NULL AND lease_until < NOW()) \
                 ORDER BY priority DESC, id ASC LIMIT 1 FOR UPDATE SKIP LOCKED \
             ) \
             RETURNING id, raw_target, source, priority, submitted_by_tg_uid, stage, meta, lease_until, attempts",
        )
        .bind(node_id)
        .bind(lease_secs.max(1).to_string())
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| {
            let id: i64 = r.get("id");
            let lease = TaskLease {
                task_id: id,
                owner_node: node_id.to_string(),
                lease_until: r.try_get("lease_until").ok().flatten(),
                attempts: r.try_get::<i32, _>("attempts").unwrap_or(0).max(0) as u32,
            };
            (
                lease,
                CrawlTask {
                    target: r.get("raw_target"),
                    source: CrawlSource::from_code(&r.get::<String, _>("source")),
                    priority: r.get("priority"),
                    submitted_by: r.get("submitted_by_tg_uid"),
                    stage: r.get("stage"),
                    meta: row_to_crawl_meta(r.get("meta")),
                },
            )
        }))
    }

    async fn renew_crawl_task_lease(&self, lease: &TaskLease, lease_secs: i64) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE crawl_submissions SET lease_until = NOW() + ($3 || ' seconds')::interval \
             WHERE id = $1 AND owner_node = $2 AND state = 'processing' \
               AND (lease_until IS NULL OR lease_until >= NOW())",
        )
        .bind(lease.task_id)
        .bind(&lease.owner_node)
        .bind(lease_secs.max(1).to_string())
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn complete_crawl_task_leased(&self, lease: &TaskLease, state: &str, reason: Option<&str>) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE crawl_submissions SET state = $3, reject_reason = $4, processed_at = NOW(), \
             lease_until = NULL, owner_node = NULL \
             WHERE id = $1 AND owner_node = $2 AND state = 'processing' \
               AND (lease_until IS NULL OR lease_until >= NOW())",
        )
        .bind(lease.task_id)
        .bind(&lease.owner_node)
        .bind(state)
        .bind(reason)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    // --- Menu = brand (2026-12-27): menus / menu_revisions / bot_menu_bindings ---

    async fn list_menus(&self) -> Result<Vec<Menu>> {
        let rows = sqlx::query(
            r#"SELECT m.id, m.brand_name, m.official_channel, m.menu_button, m.draft_doc,
                      m.published_revision_id, m.created_at, m.updated_by, m.updated_at,
                      r.version_no AS published_revision_no, r.doc AS published_doc
               FROM menus m
               LEFT JOIN menu_revisions r ON r.id = m.published_revision_id
               ORDER BY m.id ASC"#,
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_menu).collect())
    }

    async fn get_menu(&self, menu_id: i64) -> Result<Option<Menu>> {
        let row = sqlx::query(
            r#"SELECT m.id, m.brand_name, m.official_channel, m.menu_button, m.draft_doc,
                      m.published_revision_id, m.created_at, m.updated_by, m.updated_at,
                      r.version_no AS published_revision_no, r.doc AS published_doc
               FROM menus m
               LEFT JOIN menu_revisions r ON r.id = m.published_revision_id
               WHERE m.id = $1 LIMIT 1"#,
        )
        .bind(menu_id)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_menu))
    }

    async fn create_menu(
        &self,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        // §9.4：撞唯一 → `Storage("duplicate brand_name")`；无返回行即重名。
        let row = sqlx::query(
            r#"INSERT INTO menus (brand_name, official_channel, menu_button, updated_by)
               VALUES ($1, $2, $3, $4)
               ON CONFLICT (brand_name) DO NOTHING
               RETURNING id, brand_name, official_channel, menu_button, draft_doc,
                         published_revision_id, created_at, updated_by, updated_at"#,
        )
        .bind(brand_name.trim())
        .bind(official_channel.trim())
        .bind(menu_button.trim())
        .bind(updated_by)
        .fetch_optional(&self.pg)
        .await
        .map_err(menu_write_err)?;
        let Some(row) = row else {
            return Err(SousouError::Storage("duplicate brand_name".into()));
        };
        // `RETURNING` 没有 published_revision_no / published_doc 列（新菜单恒为 None）。
        Ok(row_to_menu(&row))
    }

    async fn update_menu_brand(
        &self,
        menu_id: i64,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        let row = sqlx::query(
            r#"UPDATE menus
                  SET brand_name = $2, official_channel = $3, menu_button = $4,
                      updated_by = $5, updated_at = NOW()
                WHERE id = $1
                RETURNING id, brand_name, official_channel, menu_button, draft_doc,
                          published_revision_id, created_at, updated_by, updated_at"#,
        )
        .bind(menu_id)
        .bind(brand_name.trim())
        .bind(official_channel.trim())
        .bind(menu_button.trim())
        .bind(updated_by)
        .fetch_optional(&self.pg)
        .await
        .map_err(menu_write_err)?;
        if row.is_none() {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        // `RETURNING` 不带 LEFT JOIN 的 published_revision_no / published_doc；
        // 走读路径补齐，与 memory 侧返回完整 Menu 的语义一致。
        self.get_menu(menu_id)
            .await?
            .ok_or_else(|| SousouError::NotFound(format!("menu {menu_id}")))
    }

    async fn save_menu_draft(
        &self,
        menu_id: i64,
        draft_doc: &serde_json::Value,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        let res = sqlx::query(
            r#"UPDATE menus
                  SET draft_doc = $2, updated_by = $3, updated_at = NOW()
                WHERE id = $1"#,
        )
        .bind(menu_id)
        .bind(draft_doc)
        .bind(updated_by)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        if res.rows_affected() == 0 {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        // 走既有读路径补齐 `published_revision_no` / `published_doc`（LEFT JOIN）。
        // 同 `self.get_wallet(...)` / `self.get_ad_campaign(...)` 的写法。
        self.get_menu(menu_id)
            .await?
            .ok_or_else(|| SousouError::NotFound(format!("menu {menu_id}")))
    }

    async fn publish_menu(
        &self,
        menu_id: i64,
        doc: &serde_json::Value,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('menu:' || $1::text)::bigint)")
            .bind(menu_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM menus WHERE id = $1")
            .bind(menu_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        if exists.is_none() {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        let version_no: i32 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(version_no), 0) + 1 FROM menu_revisions WHERE menu_id = $1",
        )
        .bind(menu_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let rev_row = sqlx::query(
            r#"INSERT INTO menu_revisions
                   (menu_id, version_no, doc, created_at, updated_at, published_at, published_by, note)
               VALUES ($1, $2, $3, NOW(), NOW(), NOW(), $4, $5)
               RETURNING *"#,
        )
        .bind(menu_id)
        .bind(version_no)
        .bind(doc)
        .bind(by)
        .bind(note.trim())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        let revision = row_to_menu_revision(&rev_row);
        sqlx::query(
            r#"UPDATE menus
                  SET draft_doc = $2, published_revision_id = $3,
                      updated_by = $4, updated_at = NOW()
                WHERE id = $1"#,
        )
        .bind(menu_id)
        .bind(doc)
        .bind(revision.id)
        .bind(by)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(revision)
    }

    async fn list_menu_revisions(&self, menu_id: i64) -> Result<Vec<MenuRevision>> {
        let rows = sqlx::query(
            "SELECT * FROM menu_revisions WHERE menu_id = $1 ORDER BY version_no DESC",
        )
        .bind(menu_id)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_menu_revision).collect())
    }

    async fn rollback_menu(
        &self,
        menu_id: i64,
        version_no: i32,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision> {
        let doc: Option<serde_json::Value> = sqlx::query_scalar(
            "SELECT doc FROM menu_revisions WHERE menu_id = $1 AND version_no = $2 LIMIT 1",
        )
        .bind(menu_id)
        .bind(version_no)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        let doc = doc.ok_or_else(|| {
            SousouError::NotFound(format!("menu revision {version_no} for menu {menu_id}"))
        })?;
        let note = if note.trim().is_empty() {
            format!("回滚到 v{version_no}")
        } else {
            note.trim().to_string()
        };
        self.publish_menu(menu_id, &doc, by, &note).await
    }

    async fn get_bot_menu_binding(&self, bot_username: &str) -> Result<Option<i64>> {
        let cleaned = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let menu_id: Option<i64> = sqlx::query_scalar(
            "SELECT menu_id FROM bot_menu_bindings WHERE LOWER(bot_username) = LOWER($1) LIMIT 1",
        )
        .bind(&cleaned)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(menu_id)
    }

    async fn set_bot_menu_binding(
        &self,
        bot_username: &str,
        menu_id: Option<i64>,
    ) -> Result<bool> {
        let cleaned = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let Some(menu_id) = menu_id else {
            sqlx::query(
                "DELETE FROM bot_menu_bindings WHERE LOWER(bot_username) = LOWER($1)",
            )
            .bind(&cleaned)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
            return Ok(true);
        };
        let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM menus WHERE id = $1")
            .bind(menu_id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        if exists.is_none() {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        sqlx::query(
            r#"INSERT INTO bot_menu_bindings (bot_username, menu_id)
               VALUES ($1, $2)
               ON CONFLICT (bot_username) DO UPDATE SET
                   menu_id = EXCLUDED.menu_id,
                   updated_at = NOW()"#,
        )
        .bind(&cleaned)
        .bind(menu_id)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(true)
    }

    async fn list_bot_menu_bindings(&self) -> Result<Vec<(String, i64)>> {
        let rows = sqlx::query(
            "SELECT bot_username, menu_id FROM bot_menu_bindings ORDER BY bot_username ASC",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| {
                (
                    r.try_get::<String, _>("bot_username").unwrap_or_default(),
                    r.try_get::<i64, _>("menu_id").unwrap_or_default(),
                )
            })
            .collect())
    }

    async fn set_bot_parent(
        &self,
        bot_username: &str,
        parent_bot_username: Option<&str>,
    ) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@');
        let parent = parent_bot_username
            .map(|p| p.trim().trim_start_matches('@').to_ascii_lowercase())
            .filter(|p| !p.is_empty());
        let res = sqlx::query(
            "UPDATE bot_instances SET parent_bot_username = $2, updated_at = NOW() WHERE LOWER(bot_username) = LOWER($1)",
        )
        .bind(key)
        .bind(parent)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn list_system_bots(&self) -> Result<Vec<BotInstance>> {
        let rows = sqlx::query(
            "SELECT * FROM bot_instances WHERE owner_tg_uid IS NULL ORDER BY created_at ASC, LOWER(bot_username) ASC",
        )
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_bot_instance).collect())
    }

    async fn list_ranking_defs(&self) -> Result<Vec<RankingDef>> {
        let rows = sqlx::query("SELECT * FROM ranking_defs ORDER BY key")
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows.iter().map(row_to_ranking_def).collect())
    }

    async fn upsert_ranking_def(&self, def: &RankingDef) -> Result<RankingDef> {
        let row = sqlx::query(
            "INSERT INTO ranking_defs (key, title, metric, filter, limit_n, enabled) VALUES ($1,$2,$3,$4,$5,$6) \
             ON CONFLICT (key) DO UPDATE SET title = EXCLUDED.title, metric = EXCLUDED.metric, \
                 filter = EXCLUDED.filter, limit_n = EXCLUDED.limit_n, enabled = EXCLUDED.enabled, updated_at = NOW() \
             RETURNING *",
        )
        .bind(&def.key)
        .bind(&def.title)
        .bind(&def.metric)
        .bind(&def.filter)
        .bind(def.limit_n)
        .bind(def.enabled)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_ranking_def(&row))
    }

    async fn list_ranking_entries(&self, def_key: &str) -> Result<Vec<RankingEntry>> {
        let rows = sqlx::query("SELECT * FROM ranking_entries WHERE def_key = $1 ORDER BY CASE WHEN pinned THEN 0 ELSE 1 END, CASE WHEN sort > 0 THEN sort ELSE 2147483647 END, score DESC, id")
        .bind(def_key)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(row_to_ranking_entry).collect())
    }

    async fn upsert_ranking_entry(&self, entry: &RankingEntry) -> Result<RankingEntry> {
        let row = sqlx::query("INSERT INTO ranking_entries (def_key, target, title, kind, sort, pinned, hidden, score, meta) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (def_key, target) DO UPDATE SET title = EXCLUDED.title, kind = EXCLUDED.kind, sort = EXCLUDED.sort, pinned = EXCLUDED.pinned, hidden = EXCLUDED.hidden, score = EXCLUDED.score, meta = EXCLUDED.meta, updated_at = NOW() RETURNING *")
        .bind(&entry.def_key)
        .bind(&entry.target)
        .bind(&entry.title)
        .bind(&entry.kind)
        .bind(entry.sort)
        .bind(entry.pinned)
        .bind(entry.hidden)
        .bind(entry.score)
        .bind(&entry.meta)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row_to_ranking_entry(&row))
    }

    async fn reorder_ranking_entries(&self, def_key: &str, ids: &[i64]) -> Result<usize> {
        let mut tx = self.pg.begin().await.map_err(db_err)?;
        let mut updated = 0usize;
        for (i, id) in ids.iter().enumerate() {
            let res = sqlx::query("UPDATE ranking_entries SET sort = $1, updated_at = NOW() WHERE id = $2 AND def_key = $3")
                .bind(((i + 1) * 10) as i32)
                .bind(id)
                .bind(def_key)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            updated += res.rows_affected() as usize;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(updated)
    }

    async fn delete_ranking_entry(&self, id: i64) -> Result<bool> {
        let res = sqlx::query("DELETE FROM ranking_entries WHERE id = $1")
            .bind(id)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }


    // --- 采集管理：渠道配置 + 统一采集任务队列 ---

    async fn create_search_task(&self, task: &SearchTask) -> Result<SearchTask> {
        let status = if task.status.trim().is_empty() { "running" } else { task.status.trim() };
        let filters = if task.filters.is_null() { serde_json::json!({}) } else { task.filters.clone() };
        let expires_at = task
            .expires_at
            .unwrap_or_else(|| Utc::now() + chrono::Duration::hours(24));
        let row = sqlx::query(
            r#"
            INSERT INTO search_tasks
                (query_token, entry_kind, traffic_token, bot_id, bot_username, chat_id, chat_title,
                 source_group_id, tg_user_id, user_name, keyword, filters, status,
                 result_count, latency_ms, message_id,
                 revision, interaction_count, error, expires_at, created_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,COALESCE($21, NOW()))
            RETURNING *
            "#,
        )
        .bind(&task.query_token)
        .bind(if task.entry_kind.trim().is_empty() { "bot_private" } else { task.entry_kind.trim() })
        .bind(&task.traffic_token)
        .bind(task.bot_id)
        .bind(&task.bot_username)
        .bind(task.chat_id)
        .bind(&task.chat_title)
        .bind(task.source_group_id)
        .bind(task.tg_user_id)
        .bind(&task.user_name)
        .bind(&task.keyword)
        .bind(filters)
        .bind(status)
        .bind(task.result_count)
        .bind(task.latency_ms)
        .bind(task.message_id)
        .bind(task.revision)
        .bind(task.interaction_count)
        .bind(&task.error)
        .bind(expires_at)
        .bind(task.created_at)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(Self::row_to_search_task(&row))
    }

    async fn get_search_task(&self, id: i64) -> Result<Option<SearchTask>> {
        let row = sqlx::query("SELECT * FROM search_tasks WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_search_task))
    }

    async fn get_search_task_by_token(&self, token: &str) -> Result<Option<SearchTask>> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        let row = sqlx::query(
            "SELECT * FROM search_tasks WHERE query_token = $1 ORDER BY id DESC LIMIT 1",
        )
        .bind(token)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(Self::row_to_search_task))
    }

    async fn list_search_tasks(
        &self,
        status: Option<&str>,
        entry_kind: Option<&str>,
        q: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchTask>> {
        let needle = q.map(str::trim).filter(|s| !s.is_empty());
        let rows = sqlx::query(
            r#"
            SELECT * FROM search_tasks
            WHERE ($1::text IS NULL OR status = $1)
              AND ($2::text IS NULL OR entry_kind = $2)
              AND ($3::text IS NULL
                   OR keyword ILIKE '%' || $3 || '%'
                   OR user_name ILIKE '%' || $3 || '%'
                   OR chat_title ILIKE '%' || $3 || '%'
                   OR bot_username ILIKE '%' || $3 || '%')
            ORDER BY id DESC
            LIMIT $4
            "#,
        )
        .bind(status)
        .bind(entry_kind)
        .bind(needle)
        .bind(limit.max(1) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_search_task).collect())
    }

    async fn list_search_tasks_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<SearchTask>> {
        let rows = sqlx::query(
            "SELECT * FROM search_tasks WHERE tg_user_id = $1 ORDER BY id DESC LIMIT $2",
        )
        .bind(tg_user_id)
        .bind(limit.max(1) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_search_task).collect())
    }

    async fn set_search_task_token(&self, id: i64, token: &str) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE search_tasks SET query_token = $2, updated_at = NOW() WHERE id = $1",
        )
        .bind(id)
        .bind(token)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn complete_search_task(
        &self,
        id: i64,
        status: &str,
        result_count: i32,
        latency_ms: i64,
        message_id: Option<i32>,
        error: &str,
    ) -> Result<bool> {
        let res = sqlx::query(
            r#"
            UPDATE search_tasks SET
                status = $2,
                result_count = $3,
                latency_ms = $4,
                message_id = COALESCE($5, message_id),
                error = $6,
                updated_at = NOW(),
                finished_at = CASE WHEN $2 IN ('done', 'failed') THEN NOW() ELSE finished_at END
            WHERE id = $1
            "#,
        )
        .bind(id)
        .bind(status)
        .bind(result_count)
        .bind(latency_ms)
        .bind(message_id)
        .bind(error)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn list_search_task_events(&self, task_id: i64, limit: usize) -> Result<Vec<SearchTaskEvent>> {
        let rows = sqlx::query(
            r#"
            SELECT id,
                   search_task_id AS task_id,
                   COALESCE(meta->>'legacy_kind', event_type) AS kind,
                   meta AS payload,
                   occurred_at AS created_at
            FROM traffic_events
            WHERE search_task_id = $1
            ORDER BY id ASC
            LIMIT $2
            "#,
        )
        .bind(task_id)
        .bind(limit.max(1) as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_search_task_event).collect())
    }

    async fn count_recent_search_tasks_by_user(
        &self,
        tg_user_id: i64,
        chat_id: Option<i64>,
        window_secs: i64,
    ) -> Result<i64> {
        let row = sqlx::query(
            r#"
            SELECT COUNT(*) AS n FROM search_tasks
            WHERE tg_user_id = $1
              AND ($2::bigint IS NULL OR chat_id = $2)
              AND created_at >= NOW() - ($3::bigint * INTERVAL '1 second')
            "#,
        )
        .bind(tg_user_id)
        .bind(chat_id)
        .bind(window_secs.max(1))
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.try_get::<i64, _>("n").unwrap_or(0))
    }

    async fn count_recent_search_tasks_by_chat(&self, chat_id: i64, window_secs: i64) -> Result<i64> {
        let row = sqlx::query(
            r#"
            SELECT COUNT(*) AS n FROM search_tasks
            WHERE chat_id = $1
              AND created_at >= NOW() - ($2::bigint * INTERVAL '1 second')
            "#,
        )
        .bind(chat_id)
        .bind(window_secs.max(1))
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(row.try_get::<i64, _>("n").unwrap_or(0))
    }

    async fn enqueue_bot_job(&self, job: &BotJob) -> Result<BotJob> {
        let payload = if job.payload.is_null() { serde_json::json!({}) } else { job.payload.clone() };
        let state = if job.state.trim().is_empty() { "queued" } else { job.state.trim() };
        let row = sqlx::query(
            r#"
            INSERT INTO bot_jobs
                (bot_username, chat_id, job_kind, dedupe_key, search_task_id, payload, run_at, state)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
            ON CONFLICT (dedupe_key) DO NOTHING
            RETURNING *
            "#,
        )
        .bind(&job.bot_username)
        .bind(job.chat_id)
        .bind(&job.job_kind)
        .bind(&job.dedupe_key)
        .bind(job.search_task_id)
        .bind(payload)
        .bind(job.run_at)
        .bind(state)
        .fetch_optional(&self.pg)
        .await
        .map_err(db_err)?;
        if let Some(row) = row {
            return Ok(Self::row_to_bot_job(&row));
        }
        // M-12：dedupe_key 冲突（DO NOTHING 未返回行）时读回既有 job —— 与 memory 后端
        // 「同 dedupe_key 返回既有行」语义一致；以前用 DO UPDATE SET dedupe_key=... 既
        // 命中这一步又要写一版新行（MVCC 死元组/行膨胀）。
        let key = job.dedupe_key.as_deref().unwrap_or("").trim();
        if key.is_empty() {
            return Err(SousouError::Storage("bot job dedupe conflict without dedupe_key".into()));
        }
        let existing = sqlx::query("SELECT * FROM bot_jobs WHERE dedupe_key = $1")
            .bind(key)
            .fetch_one(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(Self::row_to_bot_job(&existing))
    }

    async fn bot_job_exists_by_dedupe_key(&self, dedupe_key: &str) -> Result<bool> {
        let key = dedupe_key.trim();
        if key.is_empty() {
            return Ok(false);
        }
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM bot_jobs WHERE dedupe_key = $1 LIMIT 1)",
        )
        .bind(key)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(exists)
    }

    async fn count_bot_jobs_since(
        &self,
        chat_id: i64,
        job_kind: &str,
        template: Option<&str>,
        since: DateTime<Utc>,
    ) -> Result<usize> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM bot_jobs \
             WHERE chat_id = $1 AND job_kind = $2 AND created_at >= $3 \
               AND ($4::text IS NULL OR payload->>'template' = $4)",
        )
        .bind(chat_id)
        .bind(job_kind)
        .bind(since)
        .bind(template)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(count.max(0) as usize)
    }

    async fn claim_due_bot_jobs(
        &self,
        bot_username: &str,
        owner: &str,
        limit: usize,
        lease_secs: i64,
    ) -> Result<Vec<BotJob>> {
        let rows = sqlx::query(
            r#"
            WITH candidate AS (
                SELECT id FROM bot_jobs
                WHERE bot_username = $1
                  AND run_at <= NOW()
                  AND (state = 'queued'
                       OR (state = 'processing' AND (lease_until IS NULL OR lease_until <= NOW())))
                ORDER BY run_at ASC, id ASC
                LIMIT $3
                FOR UPDATE SKIP LOCKED
            )
            UPDATE bot_jobs j SET
                state = 'processing',
                attempts = j.attempts + 1,
                lease_owner = $2,
                lease_until = NOW() + ($4::bigint * INTERVAL '1 second'),
                updated_at = NOW()
            FROM candidate
            WHERE j.id = candidate.id
            RETURNING j.*
            "#,
        )
        .bind(bot_username)
        .bind(owner)
        .bind(limit.max(1) as i64)
        .bind(lease_secs.max(30))
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(Self::row_to_bot_job).collect())
    }

    async fn finish_bot_job(&self, id: i64, owner: &str, state: &str, error: &str) -> Result<bool> {
        // S-1 租约围栏：`lease_owner = $2` 只认当前 lease owner（对齐 complete_crawl_task_leased），
        // 租约被接管后旧 owner 的 finish 不生效（rows_affected = 0 → false）。
        let res = sqlx::query(
            r#"
            UPDATE bot_jobs SET
                state = $3,
                last_error = $4,
                lease_owner = NULL,
                lease_until = NULL,
                updated_at = NOW(),
                finished_at = CASE WHEN $3 IN ('done', 'failed') THEN NOW() ELSE finished_at END
            WHERE id = $1 AND lease_owner = $2
            "#,
        )
        .bind(id)
        .bind(owner)
        .bind(state)
        .bind(error)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn retry_bot_job(&self, id: i64, owner: &str, delay_secs: i64) -> Result<bool> {
        // S-1 租约围栏：只允许当前 lease owner 重排任务。
        let res = sqlx::query(
            r#"
            UPDATE bot_jobs SET
                state = 'queued',
                run_at = NOW() + ($3::bigint * INTERVAL '1 second'),
                lease_owner = NULL,
                lease_until = NULL,
                updated_at = NOW()
            WHERE id = $1 AND lease_owner = $2
            "#,
        )
        .bind(id)
        .bind(owner)
        .bind(delay_secs.max(1))
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn mark_group_event_once(&self, bot_username: &str, chat_id: i64, event_key: &str) -> Result<bool> {
        let res = sqlx::query(
            r#"
            INSERT INTO group_events (bot_username, chat_id, event_key)
            VALUES ($1,$2,$3)
            ON CONFLICT (bot_username, chat_id, event_key) DO NOTHING
            "#,
        )
        .bind(bot_username)
        .bind(chat_id)
        .bind(event_key)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    async fn count_group_messages_since(
        &self,
        chat_ids: &[i64],
        since: DateTime<Utc>,
    ) -> Result<HashMap<i64, i64>> {
        if chat_ids.is_empty() {
            return Ok(HashMap::new());
        }
        // 只数群消息事件（`msg:<id>`）：欢迎/验证等其它 event_key 不算消息数。
        let rows = sqlx::query(
            r#"
            SELECT chat_id, COUNT(*)::bigint AS messages
              FROM group_events
             WHERE chat_id = ANY($1)
               AND event_key LIKE 'msg:%'
               AND created_at >= $2
             GROUP BY chat_id
            "#,
        )
        .bind(chat_ids)
        .bind(since)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        let mut out = HashMap::new();
        for r in &rows {
            out.insert(r.get::<i64, _>("chat_id"), r.get::<i64, _>("messages"));
        }
        Ok(out)
    }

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

    async fn save_ranking_snapshot(&self, rank_key: &str, items: &serde_json::Value) -> Result<()> {
        sqlx::query(
            "INSERT INTO ranking_snapshots (rank_key, items, computed_at) VALUES ($1, $2, NOW()) \
             ON CONFLICT (rank_key) DO UPDATE SET items = EXCLUDED.items, computed_at = NOW()",
        )
        .bind(rank_key)
        .bind(items)
        .execute(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get_ranking_snapshot(&self, rank_key: &str) -> Result<Option<RankingSnapshot>> {
        let row = sqlx::query("SELECT * FROM ranking_snapshots WHERE rank_key = $1")
            .bind(rank_key)
            .fetch_optional(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(row_to_ranking_snapshot))
    }

    async fn keyword_search_count(
        &self,
        keyword: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<i64> {
        let needle = normalize_keyword(keyword);
        if needle.is_empty() {
            return Ok(0);
        }
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM search_logs \
             WHERE created_at >= $1 AND created_at < $2 AND query_norm = $3",
        )
        .bind(from)
        .bind(to)
        .bind(needle)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(count)
    }

    async fn hot_keywords(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<(String, i64)>> {
        let rows = sqlx::query(
            "SELECT CASE WHEN query_norm <> '' THEN query_norm ELSE lower(btrim(query_raw)) END AS kw,
                    COUNT(*)::bigint AS n
             FROM search_logs
             WHERE created_at >= $1 AND created_at < $2 AND btrim(query_raw) <> ''
             GROUP BY 1 ORDER BY n DESC, kw ASC LIMIT $3",
        )
        .bind(from)
        .bind(to)
        .bind(limit as i64)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(|r| (r.get::<String, _>("kw"), r.get::<i64, _>("n"))).collect())
    }

    async fn search_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<SearchTermCount>> {
        let rows = sqlx::query(
            "SELECT CASE WHEN query_norm <> '' THEN query_norm ELSE lower(btrim(query_raw)) END AS term, \
                    COUNT(*)::bigint AS searches, \
                    COUNT(*) FILTER (WHERE result_count = 0)::bigint AS zero_results \
             FROM search_logs \
             WHERE created_at >= $1 AND created_at < $2 AND btrim(query_raw) <> '' \
             GROUP BY 1 ORDER BY 1",
        )
        .bind(from)
        .bind(to)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|row| SearchTermCount {
                term: row.get("term"),
                searches: row.get::<i64, _>("searches").max(0) as u64,
                zero_results: row.get::<i64, _>("zero_results").max(0) as u64,
            })
            .collect())
    }

    async fn content_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        groups: &[ContentTermGroupQuery],
    ) -> Result<ContentTermCounts> {
        let totals = sqlx::query(
            "SELECT COUNT(*)::bigint AS total_docs, \
                    COUNT(DISTINCT peer_id) FILTER (WHERE peer_id IS NOT NULL AND peer_id <> 0) AS total_peers \
             FROM indexed_documents \
             WHERE status = 'indexed' AND doc_kind NOT IN ('channel', 'group') \
               AND published_at >= $1 AND published_at < $2",
        )
        .bind(from)
        .bind(to)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        let total_docs = totals.try_get::<i64, _>("total_docs").unwrap_or(0).max(0) as u64;
        let total_peers = totals.try_get::<i64, _>("total_peers").unwrap_or(0).max(0) as u64;

        let mut group_ids: Vec<String> = Vec::new();
        let mut terms: Vec<String> = Vec::new();
        for group in groups {
            let mut seen: Vec<String> = Vec::new();
            for term in &group.terms {
                let normalized = normalize_keyword(term);
                if !normalized.is_empty() && !seen.contains(&normalized) {
                    seen.push(normalized.clone());
                    group_ids.push(group.group_id.clone());
                    terms.push(normalized);
                }
            }
        }
        let mut found: HashMap<String, (u64, u64)> = HashMap::new();
        if !group_ids.is_empty() {
            let rows = sqlx::query(
                "WITH term_rows AS ( \
                    SELECT * FROM UNNEST($3::text[], $4::text[]) AS t(group_id, term) \
                 ) \
                 SELECT t.group_id, \
                        COUNT(DISTINCT d.doc_id) AS matched_docs, \
                        COUNT(DISTINCT d.peer_id) FILTER (WHERE d.peer_id IS NOT NULL AND d.peer_id <> 0) AS matched_peers \
                 FROM indexed_documents d \
                 JOIN term_rows t ON STRPOS(LOWER(d.title || ' ' || d.body), t.term) > 0 \
                 WHERE d.status = 'indexed' AND d.doc_kind NOT IN ('channel', 'group') \
                   AND d.published_at >= $1 AND d.published_at < $2 \
                 GROUP BY t.group_id",
            )
            .bind(from)
            .bind(to)
            .bind(&group_ids)
            .bind(&terms)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
            for row in rows {
                found.insert(
                    row.get("group_id"),
                    (
                        row.try_get::<i64, _>("matched_docs").unwrap_or(0).max(0) as u64,
                        row.try_get::<i64, _>("matched_peers").unwrap_or(0).max(0) as u64,
                    ),
                );
            }
        }
        let groups = groups
            .iter()
            .map(|group| {
                let (matched_docs, matched_peers) =
                    found.get(&group.group_id).copied().unwrap_or((0, 0));
                ContentTermMatchCount {
                    group_id: group.group_id.clone(),
                    matched_docs,
                    matched_peers,
                }
            })
            .collect();
        Ok(ContentTermCounts {
            total_docs,
            total_peers,
            groups,
        })
    }

    async fn append_audit_log(&self, action: &str, target: &str, detail: &serde_json::Value) -> Result<()> {
        sqlx::query("INSERT INTO admin_audit_log (action, target, detail) VALUES ($1, $2, $3)")
            .bind(action)
            .bind(target)
            .bind(detail)
            .execute(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn list_audit_log(&self, limit: usize) -> Result<Vec<AdminAuditEntry>> {
        let rows = sqlx::query("SELECT * FROM admin_audit_log ORDER BY id DESC LIMIT $1")
            .bind(limit as i64)
            .fetch_all(&self.pg)
            .await
            .map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| AdminAuditEntry {
                id: r.get("id"),
                action: r.get("action"),
                target: r.get("target"),
                detail: r.get("detail"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    async fn query_analytics(&self, days: u32, top_n: usize) -> Result<QueryAnalytics> {
        let days = days.clamp(1, 90);
        let since = Utc::now() - chrono::Duration::days(days as i64);
        let totals = sqlx::query(
            r#"
            SELECT COUNT(*) AS total,
                   COUNT(DISTINCT tg_user_id) AS users,
                   COALESCE(AVG(latency_ms), 0)::float8 AS avg_latency,
                   COALESCE(AVG((result_count = 0)::int), 0)::float8 AS zero_rate
            FROM search_logs WHERE created_at >= $1
            "#,
        )
        .bind(since)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;

        let daily = sqlx::query(
            r#"
            SELECT to_char(date_trunc('day', created_at AT TIME ZONE 'Asia/Shanghai'), 'YYYY-MM-DD') AS day,
                   COUNT(*) AS queries,
                   COUNT(DISTINCT tg_user_id) AS users,
                   COALESCE(SUM((result_count = 0)::int), 0)::bigint AS zero_result
            FROM search_logs WHERE created_at >= $1
            GROUP BY 1 ORDER BY 1
            "#,
        )
        .bind(since)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?
        .iter()
        .map(|r| DailyQueryStat {
            day: r.get("day"),
            queries: r.get("queries"),
            users: r.get("users"),
            zero_result: r.get("zero_result"),
        })
        .collect();

        let query_stats = |zero_only: bool| {
            let sql = if zero_only {
                "SELECT LOWER(TRIM(query_raw)) AS q, COUNT(*) AS c, COALESCE(AVG(result_count), 0)::float8 AS avg_results \
                 FROM search_logs WHERE created_at >= $1 AND TRIM(query_raw) <> '' AND result_count = 0 \
                 GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT $2"
            } else {
                "SELECT LOWER(TRIM(query_raw)) AS q, COUNT(*) AS c, COALESCE(AVG(result_count), 0)::float8 AS avg_results \
                 FROM search_logs WHERE created_at >= $1 AND TRIM(query_raw) <> '' \
                 GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT $2"
            };
            let pg = self.pg.clone();
            async move {
                sqlx::query(sql)
                    .bind(since)
                    .bind(top_n as i64)
                    .fetch_all(&pg)
                    .await
                    .map_err(db_err)
                    .map(|rows| {
                        rows.iter()
                            .map(|r| QueryStat {
                                query: r.get("q"),
                                count: r.get("c"),
                                avg_results: r.get("avg_results"),
                            })
                            .collect::<Vec<_>>()
                    })
            }
        };
        let top_queries = query_stats(false).await?;
        let zero_result_queries = query_stats(true).await?;

        let by_bot = sqlx::query(
            "SELECT bot_username, COUNT(*) AS c FROM search_logs WHERE created_at >= $1 GROUP BY 1 ORDER BY 2 DESC",
        )
        .bind(since)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?
        .iter()
        .map(|r| (r.get::<String, _>("bot_username"), r.get::<i64, _>("c")))
        .collect();

        Ok(QueryAnalytics {
            days,
            total_queries: totals.get("total"),
            unique_users: totals.get("users"),
            avg_latency_ms: totals.get("avg_latency"),
            zero_result_rate: totals.get("zero_rate"),
            daily,
            top_queries,
            zero_result_queries,
            by_bot,
        })
    }

    // ------------------------------------------------------------------
    // Console daily stats (控制中心「今日核心指标」日序列)
    // ------------------------------------------------------------------

    /// 返回 `days` 个北京时间自然日（含今天）的日序列：升序、连续、缺失补零。
    /// 只读现算 `search_logs` / `wallet_transactions`，不落快照、不新建表。
    async fn console_daily_stats(&self, days: u32) -> Result<Vec<ConsoleDailyStat>> {
        let days = days.clamp(1, 90) as i64;
        // 窗口起点 = 北京今天 00:00 往前推 (days-1) 天，再转回 timestamptz 作为比较基准。
        let win_start: DateTime<Utc> = sqlx::query_scalar(
            "SELECT (date_trunc('day', NOW() AT TIME ZONE 'Asia/Shanghai') - ($1::int - 1) * INTERVAL '1 day') AT TIME ZONE 'Asia/Shanghai'",
        )
        .bind(days as i32)
        .fetch_one(&self.pg)
        .await
        .map_err(db_err)?;
        let today: NaiveDate =
            sqlx::query_scalar("SELECT (NOW() AT TIME ZONE 'Asia/Shanghai')::date")
                .fetch_one(&self.pg)
                .await
                .map_err(db_err)?;

        // 1) 搜索按日聚合
        let search_rows = sqlx::query(
            r#"
            SELECT to_char((created_at AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   COUNT(*)::bigint AS searches,
                   COUNT(DISTINCT tg_user_id)::bigint AS search_users,
                   COALESCE(SUM((result_count = 0)::int), 0)::bigint AS zero_results,
                   COALESCE(AVG(latency_ms), 0)::float8 AS avg_latency,
                   COALESCE(percentile_disc(0.95) WITHIN GROUP (ORDER BY latency_ms), 0)::float8 AS p95_latency
            FROM search_logs WHERE created_at >= $1
            GROUP BY 1
            "#,
        )
        .bind(win_start)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;

        // 2) 新用户：全历史首次搜索日期落在窗口内的用户数
        let new_user_rows = sqlx::query(
            r#"
            SELECT to_char((first_at AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   COUNT(*)::bigint AS n
            FROM (SELECT tg_user_id, MIN(created_at) AS first_at
                  FROM search_logs WHERE tg_user_id IS NOT NULL GROUP BY 1) f
            WHERE first_at >= $1
            GROUP BY 1
            "#,
        )
        .bind(win_start)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;

        // 3) 资金按日聚合
        let money_rows = sqlx::query(
            r#"
            SELECT to_char((created_at AT TIME ZONE 'Asia/Shanghai')::date, 'YYYY-MM-DD') AS day,
                   COALESCE(SUM(CASE WHEN tx_kind = 'ad_spend' THEN -amount_cents ELSE 0 END), 0)::bigint AS ad_spend,
                   COALESCE(SUM(CASE WHEN tx_kind = 'usdt_deposit' THEN amount_cents ELSE 0 END), 0)::bigint AS recharged
            FROM wallet_transactions WHERE created_at >= $1
            GROUP BY 1
            "#,
        )
        .bind(win_start)
        .fetch_all(&self.pg)
        .await
        .map_err(db_err)?;

        // 合并：从 today-(days-1) 到 today 连续预填零值桶（key 与 SQL 的 to_char 输出完全一致），
        // BTreeMap 按 day 字符串升序迭代，天然满足「升序、连续」。
        let mut buckets: std::collections::BTreeMap<String, ConsoleDailyStat> =
            std::collections::BTreeMap::new();
        let mut cursor = today - chrono::Duration::days(days - 1);
        while cursor <= today {
            let key = cursor.format("%Y-%m-%d").to_string();
            buckets.insert(
                key.clone(),
                ConsoleDailyStat {
                    day: key,
                    ..Default::default()
                },
            );
            cursor += chrono::Duration::days(1);
        }

        for r in &search_rows {
            let day: String = r.get("day");
            if let Some(b) = buckets.get_mut(&day) {
                b.searches = r.get("searches");
                b.search_users = r.get("search_users");
                b.zero_results = r.get("zero_results");
                b.avg_latency_ms = r.get("avg_latency");
                b.p95_latency_ms = r.get("p95_latency");
            }
        }

        for r in &new_user_rows {
            let day: String = r.get("day");
            if let Some(b) = buckets.get_mut(&day) {
                b.new_users = r.get("n");
            }
        }

        for r in &money_rows {
            let day: String = r.get("day");
            if let Some(b) = buckets.get_mut(&day) {
                b.ad_spend_cents = r.get("ad_spend");
                b.recharged_cents = r.get("recharged");
            }
        }

        Ok(buckets.into_values().collect())
    }
}

// Keep DateTime import used cleanly
const _: fn() -> DateTime<Utc> = Utc::now;
