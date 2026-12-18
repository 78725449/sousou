//! 品牌配置：Bot 所有页面中的品牌名、官方频道、备用号都从这里取，禁止硬编码。
//! 设置 key 预留给后台「系统设置」修改；未配置时回退默认值。
//! 菜单树文本可用 `{brand}` `{latin}` `{channel}` `{backup}` 模板占位。

use serde::{Deserialize, Serialize};
use std::sync::{LazyLock, RwLock};
use sousou_index::SearchEngine;

pub const KEY_BRAND_NAME: &str = "brand_name";
pub const KEY_BRAND_LATIN: &str = "brand_latin";
pub const KEY_BRAND_CHANNEL: &str = "brand_official_channel";
pub const KEY_BRAND_BACKUP: &str = "brand_backup_bot";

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
}

impl Default for Brand {
    fn default() -> Self {
        Self {
            name: "搜搜".to_string(),
            latin: "SouSou".to_string(),
            official_channel: "@sousou_cn".to_string(),
            backup_bot: "@sousou_vip_bot".to_string(),
        }
    }
}

impl Brand {
    /// 模板展开：菜单树/设置里的品牌占位统一在这里解析。
    pub fn expand(&self, text: &str) -> String {
        text.replace("{brand}", &self.name)
            .replace("{latin}", &self.latin)
            .replace("{channel}", &self.official_channel)
            .replace("{backup}", &self.backup_bot)
    }

    pub fn share_text(&self) -> String {
        format!("来{}搜索，发现更多频道与群组", self.name)
    }
}

async fn setting(engine: &SearchEngine, key: &str, fallback: String) -> String {
    engine
        .storage
        .get_setting(key)
        .await
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(str::to_string))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

pub async fn load(engine: &SearchEngine) -> Brand {
    let d = Brand::default();
    let brand = Brand {
        name: setting(engine, KEY_BRAND_NAME, d.name).await,
        latin: setting(engine, KEY_BRAND_LATIN, d.latin).await,
        official_channel: setting(engine, KEY_BRAND_CHANNEL, d.official_channel).await,
        backup_bot: setting(engine, KEY_BRAND_BACKUP, d.backup_bot).await,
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
        };
        assert_eq!(b.expand("欢迎使用{brand}（{latin}）"), "欢迎使用星链（StarLink）");
    }
}
