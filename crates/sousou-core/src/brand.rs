//! 品牌配置：Bot / 管理后台所有页面中的品牌名、官方频道、备用号都从这里取，禁止硬编码。
//! 设置 key 预留给后台「系统设置」修改；未配置时回退默认值。
//! 菜单树文本可用 `{brand}` `{latin}` `{channel}` `{backup}` 模板占位。
//!
//! 本模块不依赖 `sousou-index`：读取设置走 `StorageRepository`（`load_from_storage`）。

use serde::{Deserialize, Serialize};
use std::sync::{LazyLock, RwLock};

pub const KEY_BRAND_NAME: &str = "brand_name";
pub const KEY_BRAND_LATIN: &str = "brand_latin";
pub const KEY_BRAND_CHANNEL: &str = "brand_official_channel";
pub const KEY_BRAND_BACKUP: &str = "brand_backup_bot";
pub const KEY_BRAND_MENU_BUTTON: &str = "brand_menu_button";
/// 输入框左下角 BotMenuButton 的默认模板：品牌英文名 + 发现（可在品牌配置中覆盖）。
pub const DEFAULT_MENU_BUTTON_TEMPLATE: &str = "{英文}发现";

/// 进程内当前品牌快照：启动时由 load 填充，后台保存品牌设置后热更新，/start 等入口按当前值渲染。
static CURRENT: LazyLock<RwLock<Brand>> = LazyLock::new(|| RwLock::new(Brand::default()));

/// 当前生效品牌（热更新，无需重启 Bot）。
pub fn current() -> Brand {
    CURRENT.read().map(|b| b.clone()).unwrap_or_default()
}

pub fn publish(brand: Brand) {
    if let Ok(mut guard) = CURRENT.write() {
        *guard = brand;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Brand {
    pub name: String,
    pub latin: String,
    pub official_channel: String,
    pub backup_bot: String,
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
            latin: "SouSou".to_string(),
            official_channel: "@sousou_cn".to_string(),
            backup_bot: "@sousou_vip_bot".to_string(),
            menu_button: DEFAULT_MENU_BUTTON_TEMPLATE.to_string(),
        }
    }
}

impl Brand {
    /// 模板展开：菜单树/设置里的品牌占位统一在这里解析。
    pub fn expand(&self, text: &str) -> String {
        // 同时支持旧英文占位与编排页展示的中文占位（{品牌}/{英文}/{频道}/{备用}）。
        text.replace("{brand}", &self.name)
            .replace("{品牌}", &self.name)
            .replace("{latin}", &self.latin)
            .replace("{英文}", &self.latin)
            .replace("{channel}", &self.official_channel)
            .replace("{频道}", &self.official_channel)
            .replace("{backup}", &self.backup_bot)
            .replace("{备用}", &self.backup_bot)
    }

    /// 输入框左下角 BotMenuButton 文案：与其他品牌变量共用同一展开规则。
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

async fn setting(
    storage: &dyn crate::traits::StorageRepository,
    key: &str,
    fallback: String,
) -> String {
    storage
        .get_setting(key)
        .await
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(str::to_string))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

/// 从存储层读取品牌配置并刷新进程内快照。
///
/// 不依赖 `SearchEngine`：调用方自行传入 `StorageRepository`（bot 侧的
/// `sousou_bot::brand::load(engine)` 是它的包装）。
pub async fn load_from_storage(storage: &dyn crate::traits::StorageRepository) -> Brand {
    let d = Brand::default();
    let brand = Brand {
        name: setting(storage, KEY_BRAND_NAME, d.name).await,
        latin: setting(storage, KEY_BRAND_LATIN, d.latin).await,
        official_channel: setting(storage, KEY_BRAND_CHANNEL, d.official_channel).await,
        backup_bot: setting(storage, KEY_BRAND_BACKUP, d.backup_bot).await,
        menu_button: setting(storage, KEY_BRAND_MENU_BUTTON, d.menu_button).await,
    };
    publish(brand.clone());
    brand
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_templates_expand() {
        let b = Brand::default();
        assert_eq!(b.expand("{brand}增长台 · {latin}"), "搜搜增长台 · SouSou");
        assert_eq!(b.expand("客服 {backup} / 频道 {channel}"), "客服 @sousou_vip_bot / 频道 @sousou_cn");
    }

    #[test]
    fn custom_brand_overrides_defaults() {
        let b = Brand {
            name: "星链".into(),
            latin: "StarLink".into(),
            official_channel: "@x".into(),
            backup_bot: "@y".into(),
            menu_button: "{英文}发现".into(),
        };
        assert_eq!(b.expand("欢迎使用{brand}（{latin}）"), "欢迎使用星链（StarLink）");
        assert_eq!(
            b.expand("欢迎使用{品牌}（{英文}）· {频道} · {备用}"),
            "欢迎使用星链（StarLink）· @x · @y"
        );
        assert_eq!(b.menu_button_text(), "StarLink发现");
        let mut custom = b.clone();
        custom.menu_button = "🔍 {品牌}搜索".into();
        assert_eq!(custom.menu_button_text(), "🔍 星链搜索");
    }
}
