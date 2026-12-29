//! PG 迁移：全部 `include_str!` 的 SQL 脚本 + 按版本登记的 `MIGRATIONS` 表 + `run_migrations`。
//!
//! 守卫 `every_migration_file_is_registered_and_included` 读本文件核对「登记 / 嵌入 / 悬空」。

use super::*;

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

const COMMAND_FLOW_SQL: &str = include_str!("../../../../migrations/0069_command_flow.sql");

const DROP_MENU_DOC_SQL: &str = include_str!("../../../../migrations/0070_drop_menu_doc.sql");

impl PostgresRedisStorage {
    /// Applies each schema script once, in order, recorded in `schema_migrations`.
    ///
    /// Runs under a session advisory lock so instances booting together do not race
    /// inside Postgres' catalog, and skips already-applied versions so a normal boot
    /// takes no DDL locks on live tables. Scripts are idempotent, so databases created
    /// before version tracking existed simply re-apply 0001 once and record it.
    pub(super) async fn run_migrations(pg: &PgPool) -> Result<()> {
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
            ("0069_command_flow", COMMAND_FLOW_SQL),
            ("0070_drop_menu_doc", DROP_MENU_DOC_SQL),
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
}
