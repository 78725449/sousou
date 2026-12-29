//! 菜单存储行类型（`menus`）与 `Menu::brand()` 投影：一个菜单 = 一个品牌。
//!
//! 旧的 MenuDoc 页面树快照（`menus.draft_doc` / `published_doc` / `menu_revisions`）
//! 已按 §11 步骤 9 删除：发布快照改走 `revision` 表（`FlowRevision`），
//! 菜单行只保留品牌三字段。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::brand::Brand;

/// 一个菜单 = 一个品牌。`brand_name` 既是菜单名也是选择器显示名和 `{品牌}` 展开值（唯一）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Menu {
    pub id: i64,
    pub brand_name: String,
    #[serde(default)]
    pub official_channel: String,
    #[serde(default)]
    pub menu_button: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub updated_by: Option<i64>,
    pub updated_at: DateTime<Utc>,
}

impl Menu {
    /// 菜单行的品牌投影（唯一来源：`menus` 三列）。
    pub fn brand(&self) -> Brand {
        Brand {
            name: self.brand_name.clone(),
            official_channel: self.official_channel.clone(),
            menu_button: self.menu_button.clone(),
        }
    }
}
