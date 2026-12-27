//! 全局配置（`AppConfig` / `RankingWeights` / 环境变量解析）。

use crate::models::BotProfileMode;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::env;
use std::sync::Arc;

/// Hot-reloadable ranking weights (editable live via Web Admin Explain sliders).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankingWeights {
    pub bm25_weight: f64,
    pub vector_weight: f64,
    pub tgcred_weight: f64,
    pub video_quality_weight: f64,
    pub engagement_weight: f64,
    pub freshness_weight: f64,
    pub bayesian_ctr_weight: f64,
    pub user_affinity_weight: f64,
    pub media_code_exact_boost: f64,
    pub bait_clip_penalty: f64,
    pub impersonation_scam_penalty: f64,
    pub simhash_hamming_threshold: u32,
    pub max_per_peer_per_page: usize,
    pub freshness_half_life_hours: f64,
    /// Relevance gate: a lexical match must reach this share of the best match's BM25.
    #[serde(default = "default_min_relative_bm25")]
    pub min_relative_bm25: f64,
    /// Relevance gate: vector-only candidates need at least this cosine similarity. The
    /// hashing fallback embedder never gets near it, so it only admits real semantic hits.
    #[serde(default = "default_min_vector_similarity")]
    pub min_vector_similarity: f64,
    /// Content quality of the channel/group (engagement, reach, activity, substance; see
    /// `sousou_algo::quality`). A small channel read far beyond its subscribers ranks up, a
    /// big channel of bought followers or a dead one ranks down. Replaces the earlier
    /// member-count-only "audience" weight, whose saved value it inherits.
    #[serde(default = "default_quality_weight", alias = "audience_weight")]
    pub quality_weight: f64,
    /// Personal taste for adult content (learned per user): adult results move up for users
    /// who seek them and down for users who never do, by at most this much. Unknown users
    /// and adult searches never push adult results down.
    #[serde(default = "default_adult_interest_weight")]
    pub adult_interest_weight: f64,
    /// R-21: exact-keyword target boost. A target with `sort > 0` gets up to this much
    /// (sort/100 scaled); an active `paid_until` adds the full amount again.
    #[serde(default = "default_keyword_target_weight")]
    pub keyword_target_weight: f64,
}

fn default_keyword_target_weight() -> f64 {
    0.35
}

fn default_adult_interest_weight() -> f64 {
    0.3
}

fn default_quality_weight() -> f64 {
    0.3
}

fn default_min_relative_bm25() -> f64 {
    0.2
}

fn default_min_vector_similarity() -> f64 {
    0.55
}

impl Default for RankingWeights {
    fn default() -> Self {
        Self {
            bm25_weight: 0.30,
            vector_weight: 0.22,
            tgcred_weight: 0.22,
            video_quality_weight: 0.16,
            engagement_weight: 0.10,
            freshness_weight: 0.08,
            bayesian_ctr_weight: 0.10,
            user_affinity_weight: 0.06,
            media_code_exact_boost: 0.65,
            bait_clip_penalty: 0.45,
            impersonation_scam_penalty: 0.42,
            simhash_hamming_threshold: 3,
            max_per_peer_per_page: 2,
            freshness_half_life_hours: 168.0, // 7 days half-life
            min_relative_bm25: default_min_relative_bm25(),
            min_vector_similarity: default_min_vector_similarity(),
            quality_weight: default_quality_weight(),
            adult_interest_weight: default_adult_interest_weight(),
            keyword_target_weight: default_keyword_target_weight(),
        }
    }
}

pub type SharedWeights = Arc<RwLock<RankingWeights>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmbeddingMode {
    LocalOnnx,
    CloudApi,
    HybridHash,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotEndpointConfig {
    pub token: String,
    pub username: String,
    pub profile_mode: BotProfileMode,
    pub companion_bot_username: Option<String>,
}

/// B08：多节点搜索时 root 路由到的远端 leaf 节点（`node_id=base_url`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteLeafPeer {
    pub node_id: String,
    pub base_url: String,
}

/// 解析 `SOUSOU_REMOTE_LEAVES`：逗号分隔的 `node_id=http://host:port`。
/// 无效条目、缺省协议或重复 node_id 会被忽略；不因配置错误阻塞启动。
pub fn parse_remote_leaf_peers(raw: &str) -> Vec<RemoteLeafPeer> {
    let mut peers: Vec<RemoteLeafPeer> = Vec::new();
    for entry in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let Some((node_id, base_url)) = entry.split_once('=') else {
            continue;
        };
        let node_id = node_id.trim();
        let base_url = base_url.trim().trim_end_matches('/');
        if node_id.is_empty()
            || base_url.is_empty()
            || !(base_url.starts_with("http://") || base_url.starts_with("https://"))
            || peers.iter().any(|p| p.node_id.eq_ignore_ascii_case(node_id))
        {
            continue;
        }
        peers.push(RemoteLeafPeer {
            node_id: node_id.to_string(),
            base_url: base_url.to_string(),
        });
    }
    peers
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    /// 垂类策略：video（默认，保护影视基线）| generic（通用）。P0/R-02 先落配置，P1 再接入 VerticalProfile。
    pub vertical_profile: String,
    pub database_url: Option<String>,
    /// P-9：PostgreSQL 连接池上限（`DATABASE_MAX_CONNECTIONS`，默认 16，clamp 1..=200）。
    pub database_max_connections: u32,
    pub redis_url: Option<String>,
    pub qdrant_url: Option<String>,
    pub qdrant_collection: String,
    pub tantivy_index_dir: String,
    /// B12：每个节点使用的物理 Tantivy shard 数（默认 1 = 单目录兼容）。
    pub lexical_shards: usize,
    pub bot_endpoints: Vec<BotEndpointConfig>,
    pub group_search_prefixes: Vec<String>,
    pub tg_api_id: i32,
    pub tg_api_hash: String,
    pub tg_sessions_dir: String,
    /// Fetch anything at all. Off: the bot, search and admin keep running, nothing is
    /// crawled, and queued crawl tasks wait until it is switched back on.
    pub crawler_enabled: bool,
    pub crawler_concurrency: usize,
    pub crawler_max_history_messages: usize,
    pub crawler_private_group_limit: i32,
    pub crawler_dead_group_days: i64,
    pub crawler_enable_similar_channels: bool,
    /// Let MTProto accounts join private `+invite` groups found while crawling. Off by
    /// default: joins land in the account's chat list and draw spam reports.
    pub crawler_join_private_invites: bool,
    /// 自动发现低于此成员数的频道/群不收录（`CRAWLER_MIN_MEMBERS`，默认 100）。
    pub crawler_min_members: i32,
    /// 链接只从成员数 ≥ 此值的主体继续扇出（`CRAWLER_EXPAND_MIN_MEMBERS`，默认 500）。
    pub crawler_expand_min_members: i32,
    /// 采集任务租约有效期（秒，`CRAWLER_LEASE_SECS`，默认 300，最小 15）。
    pub crawler_lease_secs: i64,
    /// 内容语言范围（`CRAWLER_LANGUAGES`，空/any = 不限；默认 zh 仅中文）。
    pub crawler_languages: String,
    /// AI 初筛模型（`REVIEW_API_MODEL`；空 = 不启用 AI 初筛）。
    pub review_api_model: String,
    /// AI 初筛 API 地址（`REVIEW_API_BASE`；空则回退 `embedding_api_base`）。
    pub review_api_base: String,
    /// AI 初筛 API key（`REVIEW_API_KEY`；空则回退 `embedding_api_key`）。
    pub review_api_key: String,
    /// 复核用第二模型（`REVIEW_API_MODEL_SECONDARY`）。
    pub review_api_model_secondary: Option<String>,
    /// 是否把候选池的候选自动转成采集任务（`DISCOVERY_HARVEST_ENABLED`，默认 false）。
    pub discovery_harvest_enabled: bool,
    /// 协议号 Similar 角色每日调用上限（`CRAWLER_SIMILAR_DAILY_CAP`，默认 200）。
    pub crawler_similar_daily_cap: u32,
    /// 协议号租约有效期（秒，`MTPROTO_ACCOUNT_LEASE_SECS`，默认 180，最小 15）。
    pub mtproto_account_lease_secs: i64,
    /// 四种角色租约释放后的冷却秒数（各自 env，默认 5/2/0/0）。
    pub crawler_executor_cooldown_secs: i64,
    pub crawler_executor_reserved_cooldown_secs: i64,
    pub crawler_resident_cooldown_secs: i64,
    pub crawler_similar_cooldown_secs: i64,
    /// 适配器健康熔断阈值（`ADAPTER_HEALTH_*`，默认 3 次 / 60 秒 / 30 秒）。
    pub adapter_health_failure_threshold: u32,
    pub adapter_health_cooldown_secs: i64,
    pub adapter_health_probe_lease_secs: i64,
    /// MTProto session(s) exported by `mtproto-login`, as JSON (one object or an array),
    /// loaded in addition to files in `tg_sessions_dir`. Lets a session live in an
    /// encrypted platform variable instead of a file on a volume.
    pub tg_sessions_json: String,
    pub embedding_mode: EmbeddingMode,
    pub embedding_model_name: String,
    pub embedding_dim: usize,
    pub embedding_api_base: String,
    pub embedding_api_key: String,
    pub embedding_api_model: String,
    /// Sent as `dimensions` to the embedding API (Matryoshka models such as Qwen3-Embedding
    /// can return shorter vectors). Unset: the model's native size.
    pub embedding_api_dimensions: Option<usize>,
    /// Prepended to search queries only, not to indexed documents (instruction-tuned
    /// embedders such as Qwen3-Embedding separate relevant from unrelated far better).
    pub embedding_query_instruction: String,
    pub ad_click_share_ratio: f64,
    pub payment_webhook_secret: String,
    pub public_base_url: Option<String>,
    pub admin_bind_addr: String,
    pub admin_api_token: String,
    pub tgcred_recompute_interval_secs: u64,
    /// Seed the built-in showcase channels/posts on an empty store. Defaults to on only
    /// for the embedded in-memory mode (no DATABASE_URL): the demo usernames are made up
    /// and may belong to unrelated real Telegram channels, so they must not reach a
    /// production index unless explicitly requested with SEED_DEMO_DATA=true.
    pub seed_demo_data: bool,
    /// Re-crawl public channels after this many hours to pick up new posts and links.
    pub crawler_refresh_hours: i64,
    /// Smallest group-owner earnings withdrawal accepted by `/withdraw` (cents).
    pub withdraw_min_cents: i64,
    /// Payment / recharge settings (provider-agnostic).
    pub payments_enabled: bool,
    pub payment_provider: String,
    /// actual = credit the crypto amount received; fiat = credit the ordered fiat value.
    pub payment_credit_mode: String,
    pub recharge_min_cents: i64,
    pub recharge_max_cents: i64,
    /// Old shared-secret /api/payments/usdt-webhook. Disable once EPUSDT is live.
    pub payment_legacy_webhook_enabled: bool,
    pub epusdt_base_url: String,
    pub epusdt_pid: String,
    pub epusdt_secret_key: String,
    pub epusdt_currency: String,
    pub epusdt_token: String,
    pub epusdt_network: String,
    pub epusdt_notify_url: Option<String>,
    pub epusdt_redirect_url: Option<String>,
    pub epusdt_callback_version: i32,
    /// How many units of EPUSDT_CURRENCY equal one USDT (usd -> 1.0, cny -> 7.2).
    pub epusdt_fiat_per_usd: f64,
    pub weights: SharedWeights,
    /// B09：远端 lexical indexer 写入口（`SOUSOU_REMOTE_INDEXER_URL`；空 = 本地 Tantivy）。
    pub remote_indexer_url: Option<String>,
    /// B08：多节点搜索的远端 leaf 路由表（空 = 只查本地 leaf）。
    pub remote_leaves: Vec<RemoteLeafPeer>,
    /// B08：远端 leaf 接口共享鉴权 token；未配置时回退 admin_api_token。
    pub leaf_api_token: String,
    /// B11：后台索引 janitor 执行间隔（秒）。
    pub index_janitor_interval_secs: u64,
    /// B11：catalog 历史（retired split）保留上限。
    pub index_catalog_history_limit: usize,
    /// C-2：`crawl_sync_changes` 已应用变更/墓碑的保留天数（`CRAWL_SYNC_CHANGES_TTL_DAYS`，默认 30）。
    pub crawl_sync_changes_ttl_days: i64,
    /// C-5：`curator` 角色周期复检（`rereview_all`）间隔秒数（`CURATION_REREVIEW_INTERVAL_SECS`）。
    /// 0 = 关闭周期复检（只保留后台手动触发）；默认 6 小时。
    pub curation_rereview_interval_secs: u64,
}

/// 布尔开关解析（`1/true/yes/on` 为真，其它为假；未设置走默认）。
pub fn parse_env_bool(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

/// 带最小下限的秒数解析（非法值用 `default`，再与 `min` 取大）。
pub fn parse_secs_at_least(raw: Option<&str>, default: i64, min: i64) -> i64 {
    raw.and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(default)
        .max(min)
}

/// 可选字符串（去空白、空串视为未设置）。
pub fn parse_non_empty(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

impl AppConfig {
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();

        let companion_default = env::var("COMPANION_VIDEO_BOT_USERNAME")
            .ok()
            .filter(|s| !s.trim().is_empty());

        let mut bot_endpoints = Vec::new();
        if let Ok(matrix) = env::var("BOT_MATRIX_CONFIG") {
            for entry in matrix.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let parts: Vec<&str> = entry.split('|').collect();
                if parts.len() >= 2 {
                    let mode = match parts.get(2).copied().unwrap_or("full_access") {
                        "safe_ios" => BotProfileMode::SafeIos,
                        _ => BotProfileMode::FullAccess,
                    };
                    bot_endpoints.push(BotEndpointConfig {
                        token: parts[0].trim().to_string(),
                        username: parts[1].trim().trim_start_matches('@').to_string(),
                        profile_mode: mode,
                        companion_bot_username: companion_default.clone(),
                    });
                }
            }
        }
        if bot_endpoints.is_empty() {
            if let Ok(token) = env::var("TELOXIDE_TOKEN") {
                if !token.trim().is_empty() {
                    let username = env::var("BOT_USERNAME")
                        .unwrap_or_else(|_| "sousou_search_bot".to_string());
                    bot_endpoints.push(BotEndpointConfig {
                        token,
                        username,
                        profile_mode: BotProfileMode::FullAccess,
                        companion_bot_username: companion_default,
                    });
                }
            }
        }

        let embedding_mode = match env::var("EMBEDDING_MODE")
            .unwrap_or_else(|_| "hybrid_hash".to_string())
            .to_ascii_lowercase()
            .as_str()
        {
            "local_onnx" => EmbeddingMode::LocalOnnx,
            "cloud_api" => EmbeddingMode::CloudApi,
            _ => EmbeddingMode::HybridHash,
        };

        let mut weights = RankingWeights::default();
        if let Ok(v) = env::var("RANKER_BM25_WEIGHT") {
            if let Ok(f) = v.parse() {
                weights.bm25_weight = f;
            }
        }
        if let Ok(v) = env::var("RANKER_VECTOR_WEIGHT") {
            if let Ok(f) = v.parse() {
                weights.vector_weight = f;
            }
        }
        if let Ok(v) = env::var("RANKER_TGCRED_WEIGHT") {
            if let Ok(f) = v.parse() {
                weights.tgcred_weight = f;
            }
        }
        if let Ok(v) = env::var("RANKER_VIDEO_QUALITY_WEIGHT") {
            if let Ok(f) = v.parse() {
                weights.video_quality_weight = f;
            }
        }
        if let Ok(v) = env::var("RANKER_BAIT_PENALTY") {
            if let Ok(f) = v.parse() {
                weights.bait_clip_penalty = f;
            }
        }

        let prefixes = env::var("GROUP_SEARCH_PREFIXES")
            .unwrap_or_else(|_| "搜,s ,search ".to_string())
            .split(',')
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let database_url = env::var("DATABASE_URL").ok().filter(|s| !s.is_empty());
        // P-9：连接池上限可配置（原 16 为硬编码）。非法/越界值回退默认 16。
        let database_max_connections = env::var("DATABASE_MAX_CONNECTIONS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map(|v| v.clamp(1, 200))
            .unwrap_or(16);
        let remote_indexer_url = env::var("SOUSOU_REMOTE_INDEXER_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty());
        let remote_leaves = parse_remote_leaf_peers(
            &env::var("SOUSOU_REMOTE_LEAVES").unwrap_or_default(),
        );
        // X-3: no shared/public default. An unset or empty `ADMIN_API_TOKEN` stays empty,
        // and an empty secret fails closed in the admin token check, so every `/api/admin/*`
        // endpoint answers 401 until the operator configures a real token.
        let admin_api_token = env::var("ADMIN_API_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        // X-2: the leaf/indexer token is its own secret. It no longer falls back to
        // `ADMIN_API_TOKEN`, so the admin secret is not handed to every node that talks to
        // a leaf; an unset token here also fails closed (401).
        let leaf_api_token = env::var("SOUSOU_LEAF_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        let index_janitor_interval_secs = env::var("INDEX_JANITOR_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .filter(|v: &u64| *v >= 10)
            .unwrap_or(300);
        let index_catalog_history_limit = env::var("INDEX_CATALOG_HISTORY_LIMIT")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .filter(|v: &usize| *v >= 1)
            .unwrap_or(crate::index_contract::DEFAULT_CATALOG_HISTORY_LIMIT);
        let seed_demo_data = env::var("SEED_DEMO_DATA")
            .ok()
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
            .unwrap_or(database_url.is_none());

        Self {
            vertical_profile: {
                let v = env::var("VERTICAL_PROFILE")
                    .unwrap_or_else(|_| "video".to_string())
                    .trim()
                    .to_ascii_lowercase();
                if v.is_empty() { "video".to_string() } else { v }
            },
            database_url,
            database_max_connections,
            redis_url: env::var("REDIS_URL").ok().filter(|s| !s.is_empty()),
            qdrant_url: env::var("QDRANT_URL").ok().filter(|s| !s.is_empty()),
            qdrant_collection: env::var("QDRANT_COLLECTION")
                .unwrap_or_else(|_| "sousou_docs".to_string()),
            tantivy_index_dir: env::var("TANTIVY_INDEX_DIR")
                .unwrap_or_else(|_| "./data/tantivy_index".to_string()),
            lexical_shards: env::var("SOUSOU_LEXICAL_SHARDS")
                .ok()
                .and_then(|v| v.trim().parse::<usize>().ok())
                .map(|v| v.clamp(1, 64))
                .unwrap_or(1),
            bot_endpoints,
            group_search_prefixes: prefixes,
            tg_api_id: env::var("TG_API_ID")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            tg_api_hash: env::var("TG_API_HASH").unwrap_or_default(),
            tg_sessions_dir: env::var("TG_SESSIONS_DIR")
                .unwrap_or_else(|_| "./data/sessions".to_string()),
            crawler_concurrency: env::var("CRAWLER_CONCURRENCY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(4),
            crawler_max_history_messages: env::var("CRAWLER_MAX_HISTORY_MESSAGES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(300),
            crawler_private_group_limit: env::var("CRAWLER_PRIVATE_GROUP_LIMIT_PER_ACCOUNT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(450),
            crawler_dead_group_days: env::var("CRAWLER_DEAD_GROUP_DAYS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(7),
            crawler_enable_similar_channels: env::var("CRAWLER_ENABLE_SIMILAR_CHANNELS")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(true),
            crawler_enabled: env::var("CRAWLER_ENABLED")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(true),
            crawler_join_private_invites: env::var("CRAWLER_JOIN_PRIVATE_INVITES")
                .map(|v| v == "true" || v == "1")
                .unwrap_or(false),
            tg_sessions_json: env::var("TG_SESSIONS_JSON").unwrap_or_default(),
            embedding_mode,
            embedding_model_name: env::var("EMBEDDING_MODEL_NAME")
                .unwrap_or_else(|_| "BAAI/bge-small-zh-v1.5".to_string()),
            embedding_dim: env::var("EMBEDDING_DIM")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(512),
            embedding_api_base: env::var("EMBEDDING_API_BASE")
                .unwrap_or_else(|_| "https://api.siliconflow.cn/v1".to_string()),
            embedding_api_key: env::var("EMBEDDING_API_KEY").unwrap_or_default(),
            embedding_api_model: env::var("EMBEDDING_API_MODEL")
                .unwrap_or_else(|_| "BAAI/bge-m3".to_string()),
            embedding_api_dimensions: env::var("EMBEDDING_API_DIMENSIONS").ok().and_then(|v| v.trim().parse().ok()),
            embedding_query_instruction: env::var("EMBEDDING_QUERY_INSTRUCTION")
                .map(|v| v.replace("\\n", "\n"))
                .unwrap_or_default(),
            ad_click_share_ratio: env::var("AD_CLICK_SHARE_RATIO")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.30),
            payment_webhook_secret: env::var("PAYMENT_WEBHOOK_SECRET")
                .unwrap_or_else(|_| "sousou-webhook-secret".to_string()),
            public_base_url: env::var("PUBLIC_BASE_URL")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    env::var("RAILWAY_PUBLIC_DOMAIN")
                        .ok()
                        .filter(|d| !d.trim().is_empty())
                        .map(|d| format!("https://{}", d.trim().trim_end_matches('/')))
                }),
            admin_bind_addr: env::var("PORT")
                .ok()
                .filter(|p| !p.trim().is_empty())
                .map(|p| format!("0.0.0.0:{}", p.trim()))
                .or_else(|| env::var("ADMIN_BIND_ADDR").ok())
                .unwrap_or_else(|| "0.0.0.0:8088".to_string()),
            admin_api_token,
            tgcred_recompute_interval_secs: env::var("TGCRED_RECOMPUTE_INTERVAL_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1800),
            seed_demo_data,
            crawler_refresh_hours: env::var("CRAWLER_REFRESH_HOURS")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|v: &i64| *v > 0)
                .unwrap_or(6),
            withdraw_min_cents: env::var("WITHDRAW_MIN_CENTS")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|v: &i64| *v > 0)
                .unwrap_or(1000),
            payments_enabled: env::var("PAYMENTS_ENABLED")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(false),
            payment_provider: env::var("PAYMENT_PROVIDER")
                .unwrap_or_else(|_| "epusdt".to_string()),
            payment_credit_mode: env::var("PAYMENT_CREDIT_MODE")
                .unwrap_or_else(|_| "actual".to_string()),
            recharge_min_cents: env::var("RECHARGE_MIN_CENTS")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|v: &i64| *v > 0)
                .unwrap_or(100),
            recharge_max_cents: env::var("RECHARGE_MAX_CENTS")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|v: &i64| *v > 0)
                .unwrap_or(100_000),
            payment_legacy_webhook_enabled: env::var("PAYMENTS_LEGACY_WEBHOOK_ENABLED")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(false),
            epusdt_base_url: env::var("EPUSDT_BASE_URL").unwrap_or_default(),
            epusdt_pid: env::var("EPUSDT_PID").unwrap_or_default(),
            epusdt_secret_key: env::var("EPUSDT_SECRET_KEY").unwrap_or_default(),
            epusdt_currency: env::var("EPUSDT_CURRENCY").unwrap_or_else(|_| "usd".to_string()),
            epusdt_token: env::var("EPUSDT_TOKEN").unwrap_or_else(|_| "usdt".to_string()),
            epusdt_network: env::var("EPUSDT_NETWORK").unwrap_or_else(|_| "tron".to_string()),
            epusdt_notify_url: env::var("EPUSDT_NOTIFY_URL").ok().filter(|s| !s.trim().is_empty()),
            epusdt_redirect_url: env::var("EPUSDT_REDIRECT_URL").ok().filter(|s| !s.trim().is_empty()),
            epusdt_callback_version: env::var("EPUSDT_CALLBACK_VERSION")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(2),
            epusdt_fiat_per_usd: env::var("EPUSDT_FIAT_PER_USD")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|v: &f64| *v > 0.0)
                .unwrap_or(1.0),
            crawler_min_members: env::var("CRAWLER_MIN_MEMBERS")
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(100),
            crawler_expand_min_members: env::var("CRAWLER_EXPAND_MIN_MEMBERS")
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(500),
            crawler_lease_secs: parse_secs_at_least(env::var("CRAWLER_LEASE_SECS").ok().as_deref(), 300, 15),
            crawler_languages: env::var("CRAWLER_LANGUAGES").unwrap_or_else(|_| "zh".to_string()),
            review_api_model: env::var("REVIEW_API_MODEL").unwrap_or_default(),
            review_api_base: env::var("REVIEW_API_BASE").unwrap_or_else(|_| {
                env::var("EMBEDDING_API_BASE")
                    .unwrap_or_else(|_| "https://api.siliconflow.cn/v1".to_string())
            }),
            review_api_key: env::var("REVIEW_API_KEY").unwrap_or_else(|_| {
                env::var("EMBEDDING_API_KEY").unwrap_or_default()
            }),
            review_api_model_secondary: env::var("REVIEW_API_MODEL_SECONDARY")
                .ok()
                .and_then(|v| parse_non_empty(&v)),
            discovery_harvest_enabled: env::var("DISCOVERY_HARVEST_ENABLED")
                .map(|v| parse_env_bool(&v))
                .unwrap_or(false),
            crawler_similar_daily_cap: env::var("CRAWLER_SIMILAR_DAILY_CAP")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(200),
            mtproto_account_lease_secs: parse_secs_at_least(
                env::var("MTPROTO_ACCOUNT_LEASE_SECS").ok().as_deref(),
                180,
                15,
            ),
            crawler_executor_cooldown_secs: env::var("CRAWLER_EXECUTOR_COOLDOWN_SECS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(5)
                .max(0),
            crawler_executor_reserved_cooldown_secs: env::var("CRAWLER_EXECUTOR_RESERVED_COOLDOWN_SECS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(2)
                .max(0),
            crawler_resident_cooldown_secs: env::var("CRAWLER_RESIDENT_COOLDOWN_SECS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0)
                .max(0),
            crawler_similar_cooldown_secs: env::var("CRAWLER_SIMILAR_COOLDOWN_SECS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0)
                .max(0),
            adapter_health_failure_threshold: env::var("ADAPTER_HEALTH_FAILURE_THRESHOLD")
                .ok()
                .and_then(|v| v.trim().parse::<u32>().ok())
                .filter(|v| *v > 0)
                .unwrap_or(crate::adapter_health::ADAPTER_HEALTH_DEFAULT_FAILURE_THRESHOLD),
            adapter_health_cooldown_secs: env::var("ADAPTER_HEALTH_COOLDOWN_SECS")
                .ok()
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|v| *v > 0)
                .unwrap_or(crate::adapter_health::ADAPTER_HEALTH_DEFAULT_COOLDOWN_SECS),
            adapter_health_probe_lease_secs: env::var("ADAPTER_HEALTH_PROBE_LEASE_SECS")
                .ok()
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|v| *v > 0)
                .unwrap_or(crate::adapter_health::ADAPTER_HEALTH_DEFAULT_PROBE_LEASE_SECS),
            weights: Arc::new(RwLock::new(weights)),
            remote_indexer_url,
            remote_leaves,
            leaf_api_token,
            index_janitor_interval_secs,
            index_catalog_history_limit,
            crawl_sync_changes_ttl_days: env::var("CRAWL_SYNC_CHANGES_TTL_DAYS")
                .ok()
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|v| *v > 0)
                .unwrap_or(30),
            curation_rereview_interval_secs: env::var("CURATION_REREVIEW_INTERVAL_SECS")
                .ok()
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(6 * 3600),
        }
    }
}

#[cfg(test)]
mod remote_leaf_config_tests {
    use super::*;

    #[test]
    fn remote_leaf_peers_parse_dedup_and_reject_non_http() {
        let peers = parse_remote_leaf_peers(" node-1=http://127.0.0.1:18089/ , bad, node-2=ftp://x, node-1=http://dup, node-3=https://leaf.example ");
        assert_eq!(peers.len(), 2);
        assert_eq!(peers[0].node_id, "node-1");
        assert_eq!(peers[0].base_url, "http://127.0.0.1:18089");
        assert_eq!(peers[1].base_url, "https://leaf.example");
    }
}

#[cfg(test)]
mod env_config_parse_tests {
    use super::*;

    #[test]
    fn env_bool_accepts_truthy_forms() {
        for raw in ["1", "true", "TRUE", " yes ", "on"] {
            assert!(parse_env_bool(raw), "{raw} should be true");
        }
        for raw in ["0", "false", "", "no", "off", "maybe"] {
            assert!(!parse_env_bool(raw), "{raw} should be false");
        }
    }

    #[test]
    fn secs_parse_defaults_and_clamps_to_min() {
        assert_eq!(parse_secs_at_least(None, 300, 15), 300);
        assert_eq!(parse_secs_at_least(Some("120"), 300, 15), 120);
        assert_eq!(parse_secs_at_least(Some("3"), 300, 15), 15, "below min is clamped");
        assert_eq!(parse_secs_at_least(Some("junk"), 300, 15), 300, "invalid falls back");
    }

    #[test]
    fn non_empty_trims_and_rejects_blank() {
        assert_eq!(parse_non_empty("  gpt-4o  ").as_deref(), Some("gpt-4o"));
        assert_eq!(parse_non_empty("   "), None);
        assert_eq!(parse_non_empty(""), None);
    }
}
