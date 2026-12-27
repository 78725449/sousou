//! `menu` 域存储端口（从 `StorageRepository` 按域拆出，2026-12-27）。
//!
//! 组合见 `traits.rs`：`StorageRepository: ... + MenuStore + ...`。

use super::super::*;
use async_trait::async_trait;

#[async_trait]
pub trait MenuStore: Send + Sync {
    // --- Menu = brand (2026-12-27): menus / menu_revisions / bot_menu_bindings ---
    /// 全部菜单（按 id ASC）。第一条是最早创建的菜单（主菜单兜底）。
    async fn list_menus(&self) -> Result<Vec<Menu>>;
    async fn get_menu(&self, menu_id: i64) -> Result<Option<Menu>>;
    async fn create_menu(
        &self,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu>;
    /// 改品牌三字段（品牌名唯一，重名由实现返回 Storage 错误，后台映射 400）。
    async fn update_menu_brand(
        &self,
        menu_id: i64,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu>;
    async fn save_menu_draft(
        &self,
        menu_id: i64,
        draft_doc: &serde_json::Value,
        updated_by: Option<i64>,
    ) -> Result<Menu>;
    async fn publish_menu(
        &self,
        menu_id: i64,
        doc: &serde_json::Value,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision>;
    /// 按 version_no DESC。
    async fn list_menu_revisions(&self, menu_id: i64) -> Result<Vec<MenuRevision>>;
    async fn rollback_menu(
        &self,
        menu_id: i64,
        version_no: i32,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision>;
    /// BOT 绑定的菜单 id（`bot_username` 统一 trim + 去 @ + 小写）。
    async fn get_bot_menu_binding(&self, bot_username: &str) -> Result<Option<i64>>;
    /// `None` = 删绑定；`Some(menu_id)` = upsert。返回是否写入成功。
    async fn set_bot_menu_binding(
        &self,
        bot_username: &str,
        menu_id: Option<i64>,
    ) -> Result<bool>;
    /// 全部绑定 (bot_username, menu_id)，按 bot_username ASC。
    async fn list_bot_menu_bindings(&self) -> Result<Vec<(String, i64)>>;
    async fn set_bot_parent(
        &self,
        bot_username: &str,
        parent_bot_username: Option<&str>,
    ) -> Result<bool>;
    async fn list_system_bots(&self) -> Result<Vec<BotInstance>>;
    async fn list_ranking_defs(&self) -> Result<Vec<RankingDef>>;
    async fn upsert_ranking_def(&self, def: &RankingDef) -> Result<RankingDef>;
    async fn save_ranking_snapshot(&self, rank_key: &str, items: &serde_json::Value) -> Result<()>;
    async fn get_ranking_snapshot(&self, rank_key: &str) -> Result<Option<RankingSnapshot>>;

    // --- 榜单管理：人工条目与手动排序（算法后置写 score/快照） ---
    async fn list_ranking_entries(&self, def_key: &str) -> Result<Vec<RankingEntry>>;
    /// Insert or update by unique `(def_key, target)`.
    async fn upsert_ranking_entry(&self, entry: &RankingEntry) -> Result<RankingEntry>;
    /// 按给定 id 顺序重排（10, 20, 30 ...），返回更新条数。
    async fn reorder_ranking_entries(&self, def_key: &str, ids: &[i64]) -> Result<usize>;
    async fn delete_ranking_entry(&self, id: i64) -> Result<bool>;
}
