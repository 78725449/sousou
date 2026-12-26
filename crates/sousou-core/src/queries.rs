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
// 安全过滤：与 `sousou-algo::video_vertical::{explicit_minor_age, infer_nsfw_content}`
// 语义等价的两份纯函数（core 不能依赖 algo，也不能为此新增 regex 依赖）。
//
// ⚠️ algo 侧仍是原实现；这边是**手写等价的副本**：改一处必须同步另一处。
// 后续建议：把 algo 的实现挪到 core、algo 侧只 `pub use`，届时删除本段。
// ---------------------------------------------------------------------------

/// 明文未满 18 岁的表述（"才15岁" / "十六岁" / "未满18"），返回命中的原文。
/// 调用方需先去掉空白。`"19岁"` / `"十九岁"` / `"2015岁"` 不命中。
///
/// 对应 algo 的 `AGE_DIGITS_RE = r"(\d{1,2})[岁歲]"` 与
/// `AGE_HANZI_RE = r"([一二三四五六七八九十两]{1,3})[岁歲]"`，改为按字符手写扫描。
fn explicit_minor_age(text: &str) -> Option<String> {
    for phrase in ["未满18", "未满十八", "不满18", "不满十八", "马上十八", "快十八", "快成年"] {
        if text.contains(phrase) {
            return Some(phrase.to_string());
        }
    }
    let is_age_unit = |c: char| c == '岁' || c == '歲';

    // 数字年龄：1~2 位 ASCII 数字 + 岁/歲；前面紧挨数字的不算（"2015岁"）。
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            let mut end = i;
            while end < chars.len() && chars[end].is_ascii_digit() {
                end += 1;
            }
            let digits = end - start;
            let preceded_by_digit = start > 0 && chars[start - 1].is_ascii_digit();
            if (1..=2).contains(&digits)
                && !preceded_by_digit
                && end < chars.len()
                && is_age_unit(chars[end])
            {
                if let Ok(n) = chars[start..end].iter().collect::<String>().parse::<u32>() {
                    if (1..18).contains(&n) {
                        return Some(chars[start..=end].iter().collect());
                    }
                }
            }
            i = end.max(i + 1);
        } else {
            i += 1;
        }
    }

    // 汉字年龄：1~3 个汉字数字 + 岁/歲；前面紧挨汉字数字的不算（"二十一岁"）。
    let hanzi_digit = |c: char| "零一二三四五六七八九十两".contains(c);
    let mut i = 0usize;
    while i < chars.len() {
        if hanzi_digit(chars[i]) {
            let start = i;
            let mut end = i;
            while end < chars.len() && hanzi_digit(chars[end]) {
                end += 1;
            }
            let len = end - start;
            let preceded_by_hanzi = start > 0 && hanzi_digit(chars[start - 1]);
            if (1..=3).contains(&len)
                && !preceded_by_hanzi
                && end < chars.len()
                && is_age_unit(chars[end])
            {
                if let Some(n) = parse_hanzi_number(&chars[start..end]) {
                    if (1..18).contains(&n) {
                        return Some(chars[start..=end].iter().collect());
                    }
                }
            }
            i = end.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

/// 汉字数字转数值（"十五" -> 15）。与 algo 的 `parse_hanzi_number` 同构。
fn parse_hanzi_number(s: &[char]) -> Option<u32> {
    let digit = |c: char| {
        "零一二三四五六七八九"
            .find(c)
            .map(|i| (i / '一'.len_utf8()) as u32)
            .or((c == '两').then_some(2))
    };
    match s {
        [d] if *d != '十' => digit(*d),
        ['十'] => Some(10),
        ['十', u] => Some(10 + digit(*u)?),
        [t, '十'] => Some(digit(*t)? * 10),
        [t, '十', u] => Some(digit(*t)? * 10 + digit(*u)?),
        _ => None,
    }
}

/// 除「成人标记词」外，**性相关词**同样给频道/帖子打成人标记（keyword_sets 里的 `sexual`）。
/// 这里是 `KeywordSets::default()` 里 `adult_label` + `sexual` 两个列表的副本（与 algo 一致）。
const ADULT_LABEL_TERMS: &[&str] = &[
    "番号", "有码", "中文字幕", "步兵", "骑兵", "巨乳", "人妻", "黑丝", "自拍偷", "国产剧情", "91大神",
    "麻豆", "探花", "fc2", "流出", "合集福利", "成人", "r18", "h动漫", "成人动画", "本子", "媚黑",
    "绿帽", "母狗", "抖m", "外围", "修车", "楼凤", "嫖", "淫", "反差", "黄文", "涩图", "色图",
    "真人投稿", "onlyfans", "伪娘",
];

const SEXUAL_TERMS: &[&str] = &[
    "色情", "色色", "涩涩", "裸体", "裸照", "裸聊", "全裸", "性爱", "做爱", "啪啪", "约炮", "援交",
    "破处", "白虎", "无码", "有码", "调教", "偷拍", "自慰", "露出", "私拍", "情色", "肉便器", "黄片",
    "黄色视频", "成人视频", "福利姬", "反差婊", "反差女", "里番", "肉番", "黄漫", "h漫", "工口",
    "成人动漫", "🔞", "av", "porn", "nsfw", "sex", "nude", "nudes", "xxx", "hentai",
];

/// 与 algo 的 `keywords::find_term` 等价的匹配：非 ASCII 词按子串，ASCII 词按整词。
fn find_term<'a>(haystack: &str, terms: &'a [&str]) -> Option<&'a str> {
    terms.iter().copied().find(|t| {
        if t.is_empty() {
            return false;
        }
        if !t.is_ascii() {
            return haystack.contains(t);
        }
        haystack.match_indices(t).any(|(i, _)| {
            let before = haystack[..i].chars().next_back();
            let after = haystack[i + t.len()..].chars().next();
            let is_word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
            !is_word(before) && !is_word(after)
        })
    })
}

/// 频道/帖子是否带成人标记。`codes` 非空即成人（与 algo 版一致，本模块只传 `&[]`）。
fn infer_nsfw_content(text: &str, codes: &[String]) -> bool {
    if !codes.is_empty() {
        return true;
    }
    let lower = text.to_lowercase();
    find_term(&lower, ADULT_LABEL_TERMS).is_some() || find_term(&lower, SEXUAL_TERMS).is_some()
}

/// 热搜/发现关键词共用的未成年过滤：去掉空白后只要命中明文未成年年龄就整条丢弃。
fn is_safe_keyword(kw: &str) -> bool {
    let compact: String = kw.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    explicit_minor_age(&compact).is_none()
}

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
        rows.into_iter().filter(|(kw, _)| is_safe_keyword(kw)).collect();
    let total = sanitized.len();
    let mut keywords = compute_hot_trends(sanitized, &previous);
    for row in keywords.iter_mut() {
        row.adult = infer_nsfw_content(&row.keyword, &[]);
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
        rows.into_iter().filter(|(kw, _)| is_safe_keyword(kw)).collect();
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
