pub(crate) use async_trait::async_trait;
pub(crate) use chrono::{DateTime, NaiveDate, Utc};
pub(crate) use redis::AsyncCommands;
pub(crate) use redis::aio::ConnectionManager;
pub(crate) use sousou_core::*;
pub(crate) use sqlx::postgres::PgPoolOptions;
pub(crate) use sqlx::{Connection, PgPool, Row};
pub(crate) use std::collections::HashMap;
pub(crate) use std::time::Duration;

const INIT_SQL: &str = include_str!("../../../../migrations/0001_init.sql");
const ADMIN_CONSOLE_SQL: &str = include_str!("../../../../migrations/0002_admin_console.sql");
const PEER_REVIEWS_SQL: &str = include_str!("../../../../migrations/0003_peer_reviews.sql");
const PEER_TITLE_INDEX_SQL: &str = include_str!("../../../../migrations/0004_peer_title_index.sql");
const DOC_SIMHASH_INDEX_SQL: &str = include_str!("../../../../migrations/0005_doc_simhash_index.sql");
const PEER_QUALITY_SQL: &str = include_str!("../../../../migrations/0006_peer_quality.sql");
const PAYMENT_ORDERS_SQL: &str = include_str!("../../../../migrations/0007_payment_orders.sql");
const GENERALIZE_SQL: &str = include_str!("../../../../migrations/0008_generalize.sql");
const DIMENSIONS_SQL: &str = include_str!("../../../../migrations/0009_dimensions.sql");
const BRANCHES_SQL: &str = include_str!("../../../../migrations/0010_branches.sql");
const KEYWORDS_SQL: &str = include_str!("../../../../migrations/0011_keywords.sql");
const GROUP_MODULES_SQL: &str = include_str!("../../../../migrations/0012_group_modules.sql");
const SEARCH_LOG_FIELDS_SQL: &str = include_str!("../../../../migrations/0013_search_logs_fields.sql");
const KIND_FACETS_SQL: &str = include_str!("../../../../migrations/0014_kind_facets.sql");
const DISCOVERY_LINKS_SQL: &str = include_str!("../../../../migrations/0015_discovery_links.sql");
const FEDERATION_NODES_SQL: &str = include_str!("../../../../migrations/0016_federation_nodes.sql");
const MENU_RANKINGS_SQL: &str = include_str!("../../../../migrations/0017_menu_rankings.sql");
const BOT_DOC_KIND_SQL: &str = include_str!("../../../../migrations/0018_bot_doc_kind.sql");
const GROUP_CHAT_TYPE_SQL: &str = include_str!("../../../../migrations/0019_group_chat_type.sql");
const HOT_TAXONOMY_SQL: &str = include_str!("../../../../migrations/0020_hot_taxonomy.sql");
const RANKING_ENTRIES_SQL: &str = include_str!("../../../../migrations/0021_ranking_entries.sql");
const SUBMISSION_REVIEWS_SQL: &str = include_str!("../../../../migrations/0022_submission_reviews.sql");
const PEER_OPS_SQL: &str = include_str!("../../../../migrations/0023_peer_ops.sql");
const PEER_HOT_CATEGORY_SQL: &str = include_str!("../../../../migrations/0024_peer_hot_category.sql");
const SUBMISSION_OBSERVATION_SQL: &str = include_str!("../../../../migrations/0025_submission_observation.sql");
const GROUP_CAPABILITIES_SQL: &str = include_str!("../../../../migrations/0026_group_capabilities.sql");
const HOT_RANK_CONTRACT_SQL: &str = include_str!("../../../../migrations/0027_hot_rank_contract.sql");
const RESOURCE_TIERS_SQL: &str = include_str!("../../../../migrations/0028_resource_tiers.sql");
const CRAWLER_ACCOUNT_ROLES_SQL: &str = include_str!("../../../../migrations/0029_crawler_account_roles.sql");
const COLLECTION_ORCHESTRATION_SQL: &str = include_str!("../../../../migrations/0030_collection_orchestration.sql");
const TASK_QUEUE_AND_GROUP_JOBS_SQL: &str = include_str!("../../../../migrations/0031_task_queue_and_group_jobs.sql");
const OPS_VIEW_CONTRACT_SQL: &str = include_str!("../../../../migrations/0032_ops_view_contract.sql");
const RISK_CENTER_SQL: &str = include_str!("../../../../migrations/0033_risk_center.sql");
const BOT_MENU_RANK_CLEANUP_SQL: &str = include_str!("../../../../migrations/0034_bot_menu_rank_cleanup.sql");
const MENU_TREE_SQL: &str = include_str!("../../../../migrations/0035_menu_tree.sql");
const BRAND_VARIABLES_SQL: &str = include_str!("../../../../migrations/0036_brand_variables.sql");
const BOT_MENU_SOSO_ALIGNMENT_SQL: &str = include_str!("../../../../migrations/0037_bot_menu_soso_alignment.sql");
const SUB_BOT_INSTANCES_SQL: &str = include_str!("../../../../migrations/0038_sub_bot_instances.sql");
const BOT_CLONE_MENU_SQL: &str = include_str!("../../../../migrations/0039_bot_clone_menu.sql");
const EARNING_ENGINE_SQL: &str = include_str!("../../../../migrations/0040_earning_engine.sql");
const AD_SLOTS_ORDERS_SQL: &str = include_str!("../../../../migrations/0041_ad_slots_orders.sql");
const AD_ORDER_PENDING_PAYMENT_SQL: &str = include_str!("../../../../migrations/0042_ad_order_pending_payment.sql");
const AD_KEYWORD_RANK_SQL: &str = include_str!("../../../../migrations/0043_ad_keyword_rank.sql");
const KEYWORD_TRAFFIC_SQL: &str = include_str!("../../../../migrations/0044_keyword_traffic.sql");
const TRAFFIC_UNIFIED_SQL: &str = include_str!("../../../../migrations/0045_traffic_unified.sql");
const CLONE_BOT_HOME_MENU_SQL: &str = include_str!("../../../../migrations/0046_clone_bot_home_menu.sql");
const ADMISSION_REVIEW_SQL: &str = include_str!("../../../../migrations/0047_admission_review.sql");
const VISIBILITY_STATUS_SQL: &str = include_str!("../../../../migrations/0048_visibility_status.sql");
const CRAWL_CHECKPOINT_LEASE_SQL: &str = include_str!("../../../../migrations/0049_crawl_checkpoint_lease.sql");
const USER_PREFERENCES_SESSIONS_SQL: &str = include_str!("../../../../migrations/0050_user_preferences_sessions.sql");
const NOTIFICATION_PREFERENCES_SQL: &str = include_str!("../../../../migrations/0057_notification_preferences.sql");
const ANNOTATIONS_SQL: &str = include_str!("../../../../migrations/0051_annotations.sql");
const SUBJECT_COLLECTOR_SQL: &str = include_str!("../../../../migrations/0052_subject_collector.sql");
const PUBLISH_LOCK_SQL: &str = include_str!("../../../../migrations/0053_publish_lock.sql");
const DISCOVERY_ADAPTER_SQL: &str = include_str!("../../../../migrations/0054_discovery_adapter.sql");
const RATE_LIMIT_BUDGET_SQL: &str = include_str!("../../../../migrations/0055_rate_limit_budget.sql");
const SHARED_INDEX_CATALOG_SQL: &str = include_str!("../../../../migrations/0056_shared_index_catalog.sql");
const ADAPTER_HEALTH_SQL: &str = include_str!("../../../../migrations/0058_adapter_health.sql");
const CRAWL_INCREMENTAL_SYNC_SQL: &str = include_str!("../../../../migrations/0059_crawl_incremental_sync.sql");
const RETIRE_PAGE_MENU_KIND_SQL: &str = include_str!("../../../../migrations/0060_retire_page_menu_kind.sql");
const BOT_MENUS_SQL: &str = include_str!("../../../../migrations/0061_bot_menus.sql");
const DROP_LEGACY_MENU_SQL: &str = include_str!("../../../../migrations/0062_drop_legacy_menu.sql");
const DROP_LEGACY_START_HINT_SQL: &str = include_str!("../../../../migrations/0063_drop_legacy_start_hint.sql");
const PAYMENT_OPEN_ORDER_UNIQUE_SQL: &str =
    include_str!("../../../../migrations/0064_payment_open_order_unique.sql");
const KEYWORD_TITLE_CASE_UNIQUE_SQL: &str =
    include_str!("../../../../migrations/0065_keyword_title_case_unique.sql");
const MENU_BRAND_SQL: &str = include_str!("../../../../migrations/0066_menu_brand.sql");

const GROUP_EVENT_DAILY_INDEX_SQL: &str =
    include_str!("../../../../migrations/0067_group_event_daily_index.sql");

const DOCUMENT_REACTIONS_SQL: &str = include_str!("../../../../migrations/0068_document_reactions.sql");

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


// Keep DateTime import used cleanly
const _: fn() -> DateTime<Utc> = Utc::now;


// 按域拆分的子 trait 实现（§3.3 域型布局）
mod admission;
mod ads_fulfill;
mod ads_orders;
mod ads_slots;
mod annotations;
mod bots;
mod catalog;
mod crawl;
mod earning;
mod hot;
mod menu;
mod moderation;
mod ops;
mod payments;
mod peers;
mod safety;
mod settings;
mod tasks;
mod traffic;
mod users;
mod wallet;
