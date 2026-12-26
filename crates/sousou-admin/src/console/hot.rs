//! 热搜模块：公开热搜统计与后台热搜分类/热词管理。
//! 从 console.rs 按热搜用例纵切，路由仍由 console::console_routes 统一挂载。

use super::{ApiError, ApiResult};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use chrono::Utc;
use sousou_core::*;
use crate::AdminState;

// ----------------------------------------------------------------------------
// 热搜词统计 (from search_logs, on demand — no scheduled task)
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct HotKeywordsQuery {
    /// 时间窗：today | 3d | 7d | month | 3m；缺省为 3d（近三天）。
    pub window: Option<String>,
    /// 兼容旧参数 `?days=N`。
    pub days: Option<i64>,
    pub limit: Option<usize>,
}

/// 热搜词统计（按请求实时算，不进定时任务）：
/// 支持今天 / 近三天 / 近七天 / 近一月 / 近三月 五个时间窗，
/// 并与上一时间窗对比输出趋势标记（new/up/hot），供 Bot 与 Miniapp 共用。
pub async fn public_hot_keywords(
    State(st): State<AdminState>,
    Query(q): Query<HotKeywordsQuery>,
) -> ApiResult {
    let window = q
        .window
        .as_deref()
        .and_then(HotWindow::from_code)
        .or_else(|| q.days.map(HotWindow::from_legacy_days))
        .unwrap_or(HotWindow::DEFAULT);
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let data = sousou_core::queries::hot_keywords(st.engine.storage.as_ref(), window, limit).await;
    let total = data.total;
    let keywords: Vec<serde_json::Value> = data
        .keywords
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            json!({
                "rank": i + 1,
                "keyword": r.keyword,
                "count": r.count,
                "trend": r.trend,
                "adult": r.adult,
            })
        })
        .collect();
    let windows: Vec<serde_json::Value> = HotWindow::ALL
        .iter()
        .map(|w| json!({ "code": w.code(), "label": w.label() }))
        .collect();
    Ok(Json(json!({
        "window": window.code(),
        "label": window.label(),
        "days": window.days_span(),
        "total": total,
        "windows": windows,
        "keywords": keywords,
    })))
}

#[derive(Deserialize)]
pub(super) struct HotCategoryReq {
    pub slug: Option<String>,
    pub emoji: Option<String>,
    pub name: String,
    #[serde(default)]
    pub keywords: Option<Vec<String>>,
    pub sort: Option<i32>,
    pub enabled: Option<bool>,
}

/// 能力目录 JSON（唯一来源：sousou_bot::result_views::CAPABILITIES + arg_spec）。

pub(super) async fn admin_list_hot_categories(State(st): State<AdminState>) -> ApiResult {
    let categories = st.engine.storage.list_hot_categories().await?;
    Ok(Json(json!({ "categories": categories })))
}

pub(super) async fn admin_upsert_hot_category(
    State(st): State<AdminState>,
    Json(body): Json<HotCategoryReq>,
) -> ApiResult {
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("name is required"));
    }
    let existing = st.engine.storage.list_hot_categories().await.unwrap_or_default();
    let slug = body
        .slug
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            existing
                .iter()
                .find(|c| c.name == name)
                .map(|c| c.slug.clone())
                .unwrap_or_else(|| format!("hot-{}", Utc::now().timestamp_millis()))
        });
    let sort = body.sort.unwrap_or_else(|| {
        existing
            .iter()
            .find(|c| c.slug == slug)
            .map(|c| c.sort)
            .unwrap_or_else(|| existing.iter().map(|c| c.sort).max().unwrap_or(0) + 10)
    });
    let enabled = body.enabled.unwrap_or_else(|| {
        existing.iter().find(|c| c.slug == slug).map(|c| c.enabled).unwrap_or(true)
    });
    // 后台新建/编辑只维护名称与图标；关键词种子是内部匹配数据，编辑时不得被清空。
    let keywords = body.keywords.unwrap_or_else(|| {
        existing
            .iter()
            .find(|c| c.slug == slug)
            .map(|c| c.keywords.clone())
            .unwrap_or_default()
    });
    let cat = st
        .engine
        .storage
        .upsert_hot_category(&sousou_core::HotCategory {
            id: 0,
            slug: slug.clone(),
            emoji: body.emoji.unwrap_or_default(),
            name: name.to_string(),
            keywords,
            sort,
            enabled,
        })
        .await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_category.upsert", &slug, &json!({ "name": cat.name }))
        .await;
    Ok(Json(json!({ "ok": true, "category": cat })))
}

#[derive(Deserialize)]
pub(super) struct ReorderHotCategoriesReq {
    pub slugs: Vec<String>,
}

pub(super) async fn admin_reorder_hot_categories(
    State(st): State<AdminState>,
    Json(body): Json<ReorderHotCategoriesReq>,
) -> ApiResult {
    let updated = st.engine.storage.reorder_hot_categories(&body.slugs).await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_category.reorder", "hot_categories", &json!({ "count": updated }))
        .await;
    Ok(Json(json!({ "ok": true, "updated": updated })))
}

pub(super) async fn admin_delete_hot_category(
    State(st): State<AdminState>,
    axum::extract::Path(slug): axum::extract::Path<String>,
) -> ApiResult {
    let slug = slug.trim();
    if slug.is_empty() {
        return Err(ApiError::bad_request("slug is required"));
    }
    let deleted = st.engine.storage.delete_hot_category(slug).await?;
    if !deleted {
        return Err(ApiError::not_found(format!("hot category {slug}")));
    }
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_category.delete", slug, &json!({}))
        .await;
    Ok(Json(json!({ "ok": true, "slug": slug })))
}

#[derive(Deserialize)]
pub(super) struct HotKeywordsAdminQuery {
    pub window: Option<String>,
    pub limit: Option<usize>,
    pub q: Option<String>,
}

pub(super) async fn admin_list_hot_keywords(
    State(st): State<AdminState>,
    Query(q): Query<HotKeywordsAdminQuery>,
) -> ApiResult {
    let window = q
        .window
        .as_deref()
        .and_then(HotWindow::from_code)
        .unwrap_or(HotWindow::DEFAULT);
    let limit = q.limit.unwrap_or(200).clamp(1, 1000);
    let now = Utc::now();
    let (from, to) = window.range(now);
    let rows = st.engine.storage.hot_keywords(from, to, limit.max(300)).await?;
    let categories = st.engine.storage.list_hot_categories().await.unwrap_or_default();
    let meta = st.engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let meta_map: std::collections::HashMap<String, &sousou_core::HotKeywordMeta> =
        meta.iter().map(|m| (m.keyword.to_lowercase(), m)).collect();
    let cat_names: std::collections::HashMap<i64, String> =
        categories.iter().map(|c| (c.id, c.name.clone())).collect();

    let needle = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_lowercase());
    let merged = sousou_core::hot::merge_hot_keywords(rows, &meta, true);
    let items: Vec<serde_json::Value> = merged
        .into_iter()
        .filter(|(kw, _)| needle.as_ref().map(|n| kw.to_lowercase().contains(n)).unwrap_or(true))
        .take(limit)
        .map(|(kw, count)| {
            let m = meta_map.get(&kw.to_lowercase());
            json!({
                "keyword": kw,
                "count": count,
                "category_id": m.and_then(|x| x.category_id),
                "category_name": m.and_then(|x| x.category_id).and_then(|id| cat_names.get(&id).cloned()),
                "enabled": m.map(|x| x.enabled).unwrap_or(true),
                "sort": m.map(|x| x.sort).unwrap_or(0),
                "managed": m.map(|x| x.sort > 0 || !x.enabled).unwrap_or(false),
            })
        })
        .collect();
    let cats: Vec<serde_json::Value> = categories
        .iter()
        .map(|c| json!({ "id": c.id, "slug": c.slug, "emoji": c.emoji, "name": c.name, "sort": c.sort, "enabled": c.enabled, "keywords": c.keywords }))
        .collect();
    Ok(Json(json!({
        "window": window.code(),
        "label": window.label(),
        "items": items,
        "categories": cats,
    })))
}

#[derive(Deserialize)]
pub(super) struct HotKeywordUpsertReq {
    pub keyword: String,
    pub category_id: Option<i64>,
    pub enabled: Option<bool>,
    pub sort: Option<i32>,
}

pub(super) async fn admin_upsert_hot_keyword(
    State(st): State<AdminState>,
    Json(body): Json<HotKeywordUpsertReq>,
) -> ApiResult {
    let keyword = body.keyword.trim();
    if keyword.is_empty() {
        return Err(ApiError::bad_request("keyword is required"));
    }
    let existing = st.engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let key = keyword.to_lowercase();
    let current = existing.iter().find(|m| m.keyword == key);
    let sort = body.sort.unwrap_or_else(|| {
        current
            .map(|m| m.sort)
            .filter(|s| *s > 0)
            .unwrap_or_else(|| existing.iter().map(|m| m.sort).max().unwrap_or(0) + 10)
    });
    let saved = st
        .engine
        .storage
        .upsert_hot_keyword_meta(&sousou_core::HotKeywordMeta {
            keyword: keyword.to_string(),
            category_id: body.category_id.or_else(|| current.and_then(|m| m.category_id)),
            enabled: body.enabled.unwrap_or_else(|| current.map(|m| m.enabled).unwrap_or(true)),
            sort,
        })
        .await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_keyword.upsert", &saved.keyword, &json!({ "category_id": saved.category_id }))
        .await;
    Ok(Json(json!({ "ok": true, "meta": saved })))
}

#[derive(Deserialize)]
pub(super) struct ReorderHotKeywordsReq {
    pub keywords: Vec<String>,
}

pub(super) async fn admin_reorder_hot_keywords(
    State(st): State<AdminState>,
    Json(body): Json<ReorderHotKeywordsReq>,
) -> ApiResult {
    // 热搜页里的自然热搜词可能还没有运营覆盖行；排序前先补一行默认 meta。
    let existing = st.engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let known: std::collections::HashSet<String> =
        existing.iter().map(|m| m.keyword.to_lowercase()).collect();
    for kw in &body.keywords {
        let key = kw.to_lowercase();
        if !known.contains(&key) {
            let _ = st
                .engine
                .storage
                .upsert_hot_keyword_meta(&sousou_core::HotKeywordMeta {
                    keyword: kw.clone(),
                    category_id: None,
                    enabled: true,
                    sort: 0,
                })
                .await;
        }
    }
    let updated = st.engine.storage.reorder_hot_keywords(&body.keywords).await?;
    let _ = st
        .engine
        .storage
        .append_audit_log("hot_keyword.reorder", "hot_keywords", &json!({ "count": updated }))
        .await;
    Ok(Json(json!({ "ok": true, "updated": updated })))
}
