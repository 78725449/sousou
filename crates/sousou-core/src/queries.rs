//! 能力数据查询层（core 版）：Bot 渲染器与 MiniApp（admin 公共 API）共用的只读能力实现。
//!
//! 这里不出现 Telegram / HTML / JSON 结构，只返回分类等业务数据结构；
//! Bot 适配器渲染成 PageView，MiniApp 适配器渲染成既有 `/api/*` 响应，
//! 两边使用同一份热搜、发现分类数据与安全过滤规则。
//!
//! 依赖方向：本模块只依赖 `sousou-core` 自身的模型 / trait / 聚类 / 指标工具，
//! 因此查询签名一律收 `&dyn StorageRepository`（即 `SearchEngine::storage`）而不是
//! `&SearchEngine` —— core 不能依赖 `sousou-index`，也不能依赖 `sousou-algo`。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::discover::{self, CategoryCluster, CategoryRule, CategorySpec};
use crate::discovery::record_discovery_observation;
use crate::models::{
    compute_hot_trends, HotKeywordMeta, HotKeywordRow, HotWindow, SearchTask,
};
use crate::product_pipeline::PipelineDegradation;
use crate::traits::StorageRepository;

// ---------------------------------------------------------------------------
// 任务中心 / 搜索台账
// ---------------------------------------------------------------------------

/// 任务中心 / 搜索台账：当前用户最近的关键词搜索任务（Bot 与 MiniApp 共用）。
pub async fn user_search_tasks(
    storage: &dyn StorageRepository,
    uid: i64,
    limit: usize,
) -> Vec<SearchTask> {
    storage
        .list_search_tasks_for_user(uid, limit.clamp(1, 100))
        .await
        .unwrap_or_default()
}

/// MiniApp `/api/webapp/tasks` 的响应条目：字段投影与冻结的 MiniApp UI 逐字段一致。
/// 搬到 core 是为了让 admin 不再自己复制一遍投影逻辑（见 AGENTS.md 的
/// 「禁止在 admin 侧复制热搜/聚类/增长汇总逻辑」）。
///
/// `created_at` 保持 `Option<DateTime<Utc>>`（不预格式化成字符串），这样 serde
/// 的 JSON 输出与改动前 `json!({ "created_at": t.created_at })` 逐字节一致。
#[derive(Debug, Clone, Serialize)]
pub struct WebappTaskItem {
    pub id: i64,
    pub keyword: String,
    pub status: String,
    pub result_count: i32,
    pub latency_ms: i64,
    pub entry_kind: String,
    pub created_at: Option<DateTime<Utc>>,
}

/// 任务中心的一次性读取 + 字段投影（MiniApp 契约）。
pub async fn webapp_tasks(
    storage: &dyn StorageRepository,
    uid: i64,
    limit: usize,
) -> Vec<WebappTaskItem> {
    user_search_tasks(storage, uid, limit)
        .await
        .into_iter()
        .map(|t| WebappTaskItem {
            id: t.id,
            keyword: t.keyword,
            status: t.status,
            result_count: t.result_count,
            latency_ms: t.latency_ms,
            entry_kind: t.entry_kind,
            created_at: t.created_at,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 热搜
// ---------------------------------------------------------------------------

pub struct HotKeywordsData {
    pub window: HotWindow,
    pub total: usize,
    pub keywords: Vec<HotKeywordRow>,
    pub degradation: PipelineDegradation,
}

/// 热搜时间窗：自然热度 + 后台人工顺序 + 上期趋势 + 未成年词安全过滤 + 成人标记。
/// `limit` 是返回条数（调用方自己决定截断长度）。
pub async fn hot_keywords(
    storage: &dyn StorageRepository,
    window: HotWindow,
    limit: usize,
) -> HotKeywordsData {
    let now = Utc::now();
    let (from, to) = window.range(now);
    let fetch = limit.max(300);
    let mut failed = false;
    let rows = match storage.hot_keywords(from, to, fetch).await {
        Ok(rows) => rows,
        Err(_) => {
            failed = true;
            Vec::new()
        }
    };
    let meta: Vec<HotKeywordMeta> = match storage.list_hot_keyword_meta(5000).await {
        Ok(meta) => meta,
        Err(_) => {
            failed = true;
            Vec::new()
        }
    };
    let rows = crate::hot::merge_hot_keywords(rows, &meta, false);
    let (pfrom, pto) = window.previous_range(now);
    let previous = match storage.hot_keywords(pfrom, pto, fetch).await {
        Ok(rows) => rows,
        Err(_) => {
            failed = true;
            Vec::new()
        }
    };
    let sanitized: Vec<(String, i64)> =
        rows.into_iter().filter(|(kw, _)| crate::safety::is_safe_keyword(kw)).collect();
    let total = sanitized.len();
    let mut keywords = compute_hot_trends(sanitized, &previous);
    for row in keywords.iter_mut() {
        row.adult = crate::safety::infer_nsfw_content(&row.keyword, &[]);
    }
    keywords.truncate(limit);
    let degradation = if failed {
        PipelineDegradation::degraded("hot_keywords_unavailable")
    } else {
        PipelineDegradation::healthy()
    };
    record_discovery_observation("hot_keywords", &degradation, false, failed, false);
    HotKeywordsData { window, total, keywords, degradation }
}

// ---------------------------------------------------------------------------
// 发现页分类
// ---------------------------------------------------------------------------

pub struct DiscoverData {
    pub window: HotWindow,
    pub total: usize,
    pub categories: Vec<CategoryCluster>,
    pub unmatched: Vec<(String, i64)>,
    pub degradation: PipelineDegradation,
}

/// 发现页分类命中关键词：分类来自 `hot_categories`，关键词分类归属来自搜索命中内容
/// 所写入的 `hot_keyword_meta.category_id`；分类内严格按时间窗搜索次数降序。
/// `per_category` 为每个分类取前 N 个命中关键词 + 未归类词数量上限。
pub async fn discover_categories(
    storage: &dyn StorageRepository,
    window: HotWindow,
    per_category: usize,
) -> DiscoverData {
    let now = Utc::now();
    let (from, to) = window.range(now);
    let mut hot_failed = false;
    let mut categories_failed = false;
    let mut meta_failed = false;

    let rows = match storage.hot_keywords(from, to, 500).await {
        Ok(rows) => rows,
        Err(_) => {
            hot_failed = true;
            Vec::new()
        }
    };
    let sanitized: Vec<(String, i64)> =
        rows.into_iter().filter(|(kw, _)| crate::safety::is_safe_keyword(kw)).collect();
    let total = sanitized.len();
    // Categories are admin-managed; only a storage failure falls back to built-in names.
    let stored = match storage.list_hot_categories().await {
        Ok(rows) => rows,
        Err(_) => {
            categories_failed = true;
            Vec::new()
        }
    };
    let mut category_specs: Vec<CategorySpec> = Vec::new();
    let mut id_to_index: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    if categories_failed {
        category_specs = discover::builtin_category_specs();
    } else {
        for c in stored.iter().filter(|c| c.enabled) {
            id_to_index.insert(c.id, category_specs.len());
            category_specs.push(CategorySpec { emoji: c.emoji.clone(), name: c.name.clone() });
        }
    }
    let meta: Vec<HotKeywordMeta> = match storage.list_hot_keyword_meta(5000).await {
        Ok(meta) => meta,
        Err(_) => {
            meta_failed = true;
            Vec::new()
        }
    };
    let rules: Vec<CategoryRule> = meta
        .iter()
        .map(|m| CategoryRule {
            keyword: m.keyword.clone(),
            category_index: m.category_id.and_then(|id| id_to_index.get(&id).copied()),
            enabled: m.enabled,
        })
        .collect();
    let (categories, unmatched) =
        discover::cluster_by_category(&sanitized, &category_specs, &rules, per_category);
    let reason = if hot_failed && categories_failed {
        Some("discovery_data_unavailable_builtin_categories")
    } else if categories_failed {
        Some("categories_unavailable_builtin_fallback")
    } else if hot_failed {
        Some("hot_keywords_unavailable")
    } else if meta_failed {
        Some("hot_keyword_meta_unavailable")
    } else {
        None
    };
    let degradation = PipelineDegradation::from_reason(reason.map(str::to_string));
    record_discovery_observation(
        "miniapp_category_keyword",
        &degradation,
        false,
        hot_failed,
        categories_failed,
    );
    DiscoverData { window, total, categories, unmatched, degradation }
}

// ---------------------------------------------------------------------------
// MiniApp / Bot 共用：我的群频道与增长汇总
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GrowthSummary {
    pub groups: usize,
    pub channels: usize,
    pub indexed: usize,
    pub self_on: usize,
    pub mutual_on: usize,
    pub shareable: usize,
    pub self_sent: i64,
    pub self_score: f64,
    pub mutual_sent: i64,
    pub mutual_click: i64,
    pub similar_out: i64,
    pub similar_in: i64,
    pub assist: i64,
    pub share_search: i64,
    pub recall_count: usize,
    pub optimizable: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OwnedChatView {
    pub chat_id: i64,
    pub title: String,
    pub username: Option<String>,
    pub kind: String,
    pub members: i32,
    pub online_count: i32,
    pub avg_views: f64,
    pub indexed: bool,
    pub trigger_mode: String,
    pub search_enabled: bool,
    pub search_max_units: u32,
    pub search_rate_per_user_min: u32,
    pub search_rate_per_chat_min: u32,
    pub admin_exempt: bool,
    pub bot_admin: bool,
    pub submission_status: String,
    pub optimizable: i64,
    pub safe_mode: bool,
    pub auto_delete_secs: u32,
    pub welcome_configured: bool,
    pub captcha_enabled: bool,
    pub shield_words_count: usize,
    pub timed_ads_configured: bool,
    pub allow_public_index: bool,
    pub menu_configured: bool,
    pub self_recommend: bool,
    pub mutual_push: bool,
    pub growth: serde_json::Value,
    pub security_policy: String,
    pub security_modules: serde_json::Value,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OwnerGrowthData {
    pub chats: Vec<OwnedChatView>,
    pub summary: GrowthSummary,
}

/// 群主视角的群频道列表与增长汇总。Bot 的增长台与 MiniApp `/api/webapp/growth` 共用。
pub async fn owner_growth(storage: &dyn StorageRepository, uid: i64) -> OwnerGrowthData {
    let settings = storage.list_group_settings_by_owner(uid).await.unwrap_or_default();
    let tz = crate::earning::beijing_tz();
    let fmt_ts = |t: Option<DateTime<Utc>>| {
        t.map(|x| x.with_timezone(&tz).format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default()
    };
    let mut chats = Vec::new();
    let mut summary = GrowthSummary::default();
    for gs in settings {
        let peer = if let Some(uname) = gs.chat_username.as_deref() {
            storage.find_peer_by_username(uname).await.ok().flatten()
        } else {
            None
        };
        let sec = storage
            .get_setting(&format!("group_security:{}", gs.chat_id))
            .await
            .ok()
            .flatten();
        let security_policy = sec
            .as_ref()
            .and_then(|v| v.get("strategy"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let security_modules = sec
            .as_ref()
            .and_then(|v| v.get("modules"))
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));
        let kind = if gs.chat_type.eq_ignore_ascii_case("channel") { "channel" } else { "group" };
        let growth = storage
            .get_setting(&format!("group_growth:{}", gs.chat_id))
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| serde_json::json!({}));
        let self_recommend = growth.get("self_recommend").and_then(|v| v.as_bool()).unwrap_or(false);
        let mutual_push = growth.get("mutual_push").and_then(|v| v.as_bool()).unwrap_or(false);
        let gnum = |k: &str| growth.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
        let growth_json = serde_json::json!({
            "self_interval_days": growth
                .get("self_recommend_interval_days")
                .and_then(|v| v.as_i64())
                .unwrap_or(1),
            "self_sent": gnum("self_sent"),
            "self_score": growth.get("self_score").and_then(|v| v.as_f64()).unwrap_or(0.0),
            "mutual_sent": gnum("mutual_sent"),
            "mutual_click": gnum("mutual_click"),
            "similar_out": gnum("similar_out"),
            "similar_in": gnum("similar_in"),
            "assist": gnum("assist"),
            "share_search": gnum("share_search"),
        });
        // 审核记录主键是主体规范 ID（TgPeer.id），不是 Telegram 会话 ID。
        let submission = match peer.as_ref().map(|p| p.id) {
            Some(peer_id) => storage.get_admission_review_by_chat(peer_id).await.ok().flatten(),
            None => None,
        };
        let submission_status = submission.as_ref().map(|s| s.flow_status.clone()).unwrap_or_default();
        let mut optimizable = 0i64;
        if gs.welcome_config.is_none() {
            optimizable += 1;
        }
        if !gs.captcha_enabled {
            optimizable += 1;
        }
        if gs.shield_words.is_empty() {
            optimizable += 1;
        }
        if gs.timed_ads.is_none() {
            optimizable += 1;
        }
        let indexed = peer.as_ref().map(|p| p.is_indexed()).unwrap_or(false);
        summary.optimizable += optimizable;
        if kind == "channel" {
            summary.channels += 1;
        } else {
            summary.groups += 1;
        }
        if indexed {
            summary.indexed += 1;
        }
        if self_recommend {
            summary.self_on += 1;
        }
        if mutual_push {
            summary.mutual_on += 1;
        }
        if gs.chat_username.is_some() {
            summary.shareable += 1;
        }
        summary.self_sent += gnum("self_sent");
        summary.self_score += growth.get("self_score").and_then(|v| v.as_f64()).unwrap_or(0.0);
        summary.mutual_sent += gnum("mutual_sent");
        summary.mutual_click += gnum("mutual_click");
        summary.similar_out += gnum("similar_out");
        summary.similar_in += gnum("similar_in");
        summary.assist += gnum("assist");
        summary.share_search += gnum("share_search");
        if !indexed || !self_recommend || !mutual_push {
            summary.recall_count += 1;
        }
        chats.push(OwnedChatView {
            chat_id: gs.chat_id,
            title: gs.chat_title,
            username: gs.chat_username,
            kind: kind.to_string(),
            members: peer.as_ref().map(|p| p.member_count).unwrap_or(0),
            online_count: peer.as_ref().map(|p| p.online_count).unwrap_or(0),
            avg_views: peer.as_ref().map(|p| p.avg_views).unwrap_or(0.0),
            indexed,
            trigger_mode: gs.trigger_mode,
            search_enabled: gs.search_enabled,
            search_max_units: gs.search_max_units,
            search_rate_per_user_min: gs.search_rate_per_user_min,
            search_rate_per_chat_min: gs.search_rate_per_chat_min,
            admin_exempt: gs.admin_exempt,
            bot_admin: gs.bot_is_admin,
            submission_status,
            optimizable,
            safe_mode: gs.safe_mode,
            auto_delete_secs: gs.auto_delete_secs,
            welcome_configured: gs.welcome_config.is_some(),
            captcha_enabled: gs.captcha_enabled,
            shield_words_count: gs.shield_words.len(),
            timed_ads_configured: gs.timed_ads.is_some(),
            allow_public_index: gs.allow_public_index,
            menu_configured: gs.menu_config.is_some(),
            self_recommend,
            mutual_push,
            growth: growth_json,
            security_policy,
            security_modules,
            created_at: fmt_ts(gs.created_at),
            updated_at: fmt_ts(gs.updated_at),
        });
    }
    OwnerGrowthData { chats, summary }
}
