//! 品牌值对象：品牌名（= 菜单名 = `{品牌}` 展开值）、官方频道、Telegram 聊天菜单按钮文案。
//! 品牌不再是全局单例：唯一事实源是 `menus` 表（一个菜单 = 一个品牌），进程内不再有 `CURRENT` 快照。
//! 解析：BOT → 绑定 → 菜单 → 品牌（见 `brand_for_bot` / `brand::primary_brand`）。

use serde::{Deserialize, Serialize};

/// Telegram BotMenuButton（聊天窗口左下角、打开 MiniApp 的入口按钮）默认文案模板。
pub const DEFAULT_MENU_BUTTON_TEMPLATE: &str = "{品牌}发现";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Brand {
    /// 品牌名 = 菜单名 = 选择器显示名 = `{品牌}`/`{brand}` 展开值（纯文本，不插变量）。
    pub name: String,
    /// 每品牌独立的官方频道（earn 关注奖励读它；`{频道}`/`{channel}` 展开值）。
    #[serde(default)]
    pub official_channel: String,
    /// Telegram `setChatMenuButton` 文案，默认 `{品牌}发现`。
    #[serde(default = "default_menu_button")]
    pub menu_button: String,
}

fn default_menu_button() -> String {
    DEFAULT_MENU_BUTTON_TEMPLATE.to_string()
}

impl Default for Brand {
    fn default() -> Self {
        Self {
            name: "搜搜".to_string(),
            official_channel: "@sousou_cn".to_string(),
            menu_button: DEFAULT_MENU_BUTTON_TEMPLATE.to_string(),
        }
    }
}

impl Brand {
    /// 模板展开：菜单树/设置里的品牌占位统一在这里解析。
    /// 历史文案兼容：`{英文}`/`{latin}` → `name`，`{备用}`/`{backup}` → 空串。
    pub fn expand(&self, text: &str) -> String {
        text.replace("{brand}", &self.name)
            .replace("{品牌}", &self.name)
            .replace("{latin}", &self.name)
            .replace("{英文}", &self.name)
            .replace("{channel}", &self.official_channel)
            .replace("{频道}", &self.official_channel)
            .replace("{backup}", "")
            .replace("{备用}", "")
    }

    /// 聊天菜单按钮文案：与其他品牌变量共用同一展开规则；空则用默认模板。
    pub fn menu_button_text(&self) -> String {
        let expanded = self.expand(&self.menu_button);
        let expanded = expanded.trim();
        if expanded.is_empty() {
            self.expand(DEFAULT_MENU_BUTTON_TEMPLATE)
        } else {
            expanded.to_string()
        }
    }

    pub fn share_text(&self) -> String {
        format!("来{}搜索，发现更多频道与群组", self.name)
    }
}

/// 主品牌 = 最早创建的菜单（`list_menus` 按 id ASC 第一条）的品牌；没有任何菜单则 `Brand::default()`。
/// 用于后台壳层 / MiniApp 公开接口 / 未绑定的系统 BOT 兜底。
pub async fn primary_brand(storage: &dyn crate::traits::StorageRepository) -> Brand {
    storage
        .list_menus()
        .await
        .ok()
        .and_then(|menus| menus.into_iter().next())
        .map(|menu| menu.brand())
        .unwrap_or_default()
}

/// 按 BOT 解析品牌（BOT → 绑定 → 菜单 → 品牌）：
/// 1. 该 BOT 的菜单绑定 → 该菜单的品牌；
/// 2. 否则若是 DB 克隆 BOT 且父 BOT 有绑定 → 父 BOT 菜单的品牌；
/// 3. 否则 `primary_brand`。
pub async fn brand_for_bot(
    storage: &dyn crate::traits::StorageRepository,
    bot_username: &str,
) -> Brand {
    let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
    if let Ok(Some(menu_id)) = storage.get_bot_menu_binding(&key).await {
        if let Ok(Some(menu)) = storage.get_menu(menu_id).await {
            return menu.brand();
        }
    }
    if let Ok(Some(inst)) = storage.get_bot_instance(&key).await {
        if let Some(parent) = inst
            .parent_bot_username
            .as_deref()
            .map(|p| p.trim().trim_start_matches('@').to_ascii_lowercase())
        {
            if let Ok(Some(menu_id)) = storage.get_bot_menu_binding(&parent).await {
                if let Ok(Some(menu)) = storage.get_menu(menu_id).await {
                    return menu.brand();
                }
            }
        }
    }
    primary_brand(storage).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_templates_expand() {
        let b = Brand::default();
        assert_eq!(b.expand("{brand}增长台"), "搜搜增长台");
        assert_eq!(b.expand("客服 {backup} / 频道 {channel}"), "客服  / 频道 @sousou_cn");
    }

    #[test]
    fn legacy_latin_and_backup_tokens_stay_compatible() {
        let b = Brand {
            name: "星链".into(),
            official_channel: "@x".into(),
            menu_button: "{英文}发现".into(),
        };
        assert_eq!(b.expand("欢迎使用{品牌}（{英文}）· {频道} · {备用}"), "欢迎使用星链（星链）· @x · ");
        assert_eq!(b.expand("{latin}"), "星链");
        assert_eq!(b.menu_button_text(), "星链发现");
        let mut custom = b.clone();
        custom.menu_button = "🔍 {品牌}搜索".into();
        assert_eq!(custom.menu_button_text(), "🔍 星链搜索");
    }

    #[test]
    fn empty_menu_button_falls_back_to_default_template() {
        let b = Brand { name: "星链".into(), official_channel: String::new(), menu_button: "  ".into() };
        assert_eq!(b.menu_button_text(), "星链发现");
    }
}
