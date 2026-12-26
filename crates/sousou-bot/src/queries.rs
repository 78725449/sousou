//! 能力数据查询层（Bot 适配薄层）：Bot 渲染器与 MiniApp（admin 公共 API）共用的只读能力实现。
//!
//! 实现已下沉到 `sousou_core::queries`（core 只依赖 `StorageRepository`，不依赖
//! `sousou-index` / `sousou-algo`）。本文件只保留 **收 `&SearchEngine` 的薄包装**，
//! 让 Bot 侧既有调用点（`crate::queries::hot_keywords(ctx.engine(), ...)` 等 9 处）保持不变：
//! 包装把 `engine.storage` 透传给 core 版实现。
//!
//! 仍然只留在这里的：`me_assets`（要 `&dyn CapabilityContext`，是 bot 自己的 trait）。

use sousou_core::HotWindow;
use sousou_core::{GroupSettings, SearchTask};
use sousou_index::SearchEngine;

/// 数据结构的唯一实现已搬到 `sousou_core::queries`；这里 `pub use` 让
/// `crate::queries::HotKeywordsData` 等旧路径继续可用。
pub use sousou_core::queries::{
    DiscoverData, GrowthSummary, HotKeywordsData, OwnedChatView, OwnerGrowthData, WebappTaskItem,
};

/// 任务中心 / 搜索台账：当前用户最近的关键词搜索任务（Bot 与 MiniApp 共用）。
pub async fn user_search_tasks(engine: &SearchEngine, uid: i64, limit: usize) -> Vec<SearchTask> {
    sousou_core::queries::user_search_tasks(engine.storage.as_ref(), uid, limit).await
}

/// MiniApp 任务中心的字段投影（薄包装，供 bot 侧如有需要时调用）。
pub async fn webapp_tasks(engine: &SearchEngine, uid: i64, limit: usize) -> Vec<WebappTaskItem> {
    sousou_core::queries::webapp_tasks(engine.storage.as_ref(), uid, limit).await
}

/// 热搜时间窗：自然热度 + 后台人工顺序 + 上期趋势 + 未成年词安全过滤 + 成人标记。
pub async fn hot_keywords(engine: &SearchEngine, window: HotWindow, limit: usize) -> HotKeywordsData {
    sousou_core::queries::hot_keywords(engine.storage.as_ref(), window, limit).await
}

/// 发现页分类命中关键词（分类来自 `hot_categories`，归属来自 `hot_keyword_meta`）。
pub async fn discover_categories(
    engine: &SearchEngine,
    window: HotWindow,
    per_category: usize,
) -> DiscoverData {
    sousou_core::queries::discover_categories(engine.storage.as_ref(), window, per_category).await
}

/// 群主视角的群频道列表与增长汇总。Bot 的增长台与 MiniApp `/api/webapp/growth` 共用。
pub async fn owner_growth(engine: &SearchEngine, uid: i64) -> OwnerGrowthData {
    sousou_core::queries::owner_growth(engine.storage.as_ref(), uid).await
}

// ---------------------------------------------------------------------------
// 仍留在 bot 的：需要 `&dyn CapabilityContext`（bot 自己的 trait）
// ---------------------------------------------------------------------------

use crate::context::CapabilityContext;

pub(crate) struct MeAssets {
    pub(crate) owned: Vec<GroupSettings>,
    pub(crate) groups: Vec<GroupSettings>,
    pub(crate) channels: Vec<GroupSettings>,
}

pub(crate) async fn me_assets(ctx: &dyn CapabilityContext, uid: i64) -> MeAssets {
    let owned = ctx
        .engine()
        .storage
        .list_group_settings_by_owner(uid)
        .await
        .unwrap_or_default();
    let channels: Vec<GroupSettings> = owned
        .iter()
        .filter(|g| g.chat_type.eq_ignore_ascii_case("channel"))
        .cloned()
        .collect();
    let groups: Vec<GroupSettings> = owned
        .iter()
        .filter(|g| !g.chat_type.eq_ignore_ascii_case("channel"))
        .cloned()
        .collect();
    MeAssets { owned, groups, channels }
}
