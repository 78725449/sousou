//! 菜单存储行类型（`menus` / `menu_revisions`）与 `Menu::brand()` 投影：一个菜单 = 一个品牌。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    #[serde(default)]
    pub draft_doc: Value,
    #[serde(default)]
    pub published_revision_id: Option<i64>,
    #[serde(default)]
    pub published_revision_no: Option<i32>,
    #[serde(default)]
    pub published_doc: Option<Value>,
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

/// 已发布菜单版本（不可变）；回滚追加一条新版本。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuRevision {
    pub id: i64,
    pub menu_id: i64,
    pub version_no: i32,
    pub doc: Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub published_by: Option<i64>,
    #[serde(default)]
    pub note: String,
}
