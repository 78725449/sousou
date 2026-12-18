//! Bot 资料（Telegram Bot Profile）唯一模型。
//!
//! 一份契约同时服务平台自营 Bot 与未来用户克隆的子 Bot：
//! - Bot API 可设置：名称（setMyName）、简介（setMyShortDescription）、描述（setMyDescription）、
//!   命令（setMyCommands）、聊天菜单按钮（setChatMenuButton）。
//! - 仅 @BotFather 可设置（Bot API 不可改）：头像、@username、主 Mini App（资料页「打开应用」）。
//! 克隆 Bot 对齐校验统一使用 `ResolvedBotProfile::diff`，供后续收益发放/能力禁用判定复用。

use crate::brand::Brand;
use serde::{Deserialize, Serialize};
use sousou_index::SearchEngine;
use teloxide::payloads::{SetMyDescriptionSetters, SetMyNameSetters, SetMyShortDescriptionSetters};
use teloxide::requests::Requester;
use teloxide::Bot;

pub const KEY_PROFILE_NAME: &str = "bot_profile_name";
pub const KEY_PROFILE_SHORT_DESCRIPTION: &str = "bot_profile_short_description";
pub const KEY_PROFILE_DESCRIPTION: &str = "bot_profile_description";

pub const NAME_MAX_CHARS: usize = 64;
pub const SHORT_DESCRIPTION_MAX_CHARS: usize = 120;
pub const DESCRIPTION_MAX_CHARS: usize = 512;

pub const DEFAULT_PROFILE_NAME: &str = "{英文}{品牌}";
pub const DEFAULT_SHORT_DESCRIPTION: &str = "🔍 发送关键词，寻找群组、频道与视频 · {品牌}";
pub const DEFAULT_DESCRIPTION: &str = "{品牌}（{英文}）：Telegram 全网搜索。\n\n发送关键词即可搜索群组、频道和视频；在任意聊天输入 @机器人用户名 关键词 也能直接搜。\n\n把我拉进群并设为管理员，群成员即可在群内搜索，搜索结果自动清理；群主可赚取搜索分成。\n\n官方频道：{频道} · 备用号：{备用}";

/// 可持久化的资料模板（支持 {品牌} {英文} {频道} {备用}）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BotProfile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub short_description: String,
    #[serde(default)]
    pub description: String,
}

impl Default for BotProfile {
    fn default() -> Self {
        Self {
            name: DEFAULT_PROFILE_NAME.to_string(),
            short_description: DEFAULT_SHORT_DESCRIPTION.to_string(),
            description: DEFAULT_DESCRIPTION.to_string(),
        }
    }
}

/// 按当前品牌展开并裁剪到 Telegram Bot API 限制后的资料；可直接推送到任何 Bot。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResolvedBotProfile {
    pub name: String,
    pub short_description: String,
    pub description: String,
}

impl ResolvedBotProfile {
    /// 与实测资料比对，返回不一致字段；克隆 Bot 对齐判定 / 改资料后禁用能力统一走这里。
    pub fn diff(&self, actual: &ResolvedBotProfile) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.name.trim() != actual.name.trim() {
            out.push("name");
        }
        if self.short_description.trim() != actual.short_description.trim() {
            out.push("short_description");
        }
        if self.description.trim() != actual.description.trim() {
            out.push("description");
        }
        out
    }

    pub fn matches(&self, actual: &ResolvedBotProfile) -> bool {
        self.diff(actual).is_empty()
    }
}

fn clamp_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

impl BotProfile {
    pub fn resolved(&self, brand: &Brand) -> ResolvedBotProfile {
        let pick = |raw: &str, fallback: &str| {
            let expanded = brand.expand(raw);
            if expanded.trim().is_empty() {
                brand.expand(fallback)
            } else {
                expanded.trim().to_string()
            }
        };
        ResolvedBotProfile {
            name: clamp_chars(&pick(&self.name, DEFAULT_PROFILE_NAME), NAME_MAX_CHARS),
            short_description: clamp_chars(
                &pick(&self.short_description, DEFAULT_SHORT_DESCRIPTION),
                SHORT_DESCRIPTION_MAX_CHARS,
            ),
            description: clamp_chars(
                &pick(&self.description, DEFAULT_DESCRIPTION),
                DESCRIPTION_MAX_CHARS,
            ),
        }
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

pub async fn load(engine: &SearchEngine, _brand: &Brand) -> BotProfile {
    let d = BotProfile::default();
    BotProfile {
        name: setting(engine, KEY_PROFILE_NAME, d.name).await,
        short_description: setting(engine, KEY_PROFILE_SHORT_DESCRIPTION, d.short_description).await,
        description: setting(engine, KEY_PROFILE_DESCRIPTION, d.description).await,
    }
}

/// 后台保存资料后立即推送到指定 Bot Token（主 Bot 与未来克隆 Bot 共用）。
pub async fn push_to_token(token: &str, profile: &ResolvedBotProfile) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("empty bot token".to_string());
    }
    let bot = Bot::new(token);
    bot.set_my_name()
        .name(profile.name.clone())
        .await
        .map_err(|e| format!("setMyName: {e}"))?;
    bot.set_my_short_description()
        .short_description(profile.short_description.clone())
        .await
        .map_err(|e| format!("setMyShortDescription: {e}"))?;
    bot.set_my_description()
        .description(profile.description.clone())
        .await
        .map_err(|e| format!("setMyDescription: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_resolves_with_brand_variables() {
        let brand = Brand::default();
        let resolved = BotProfile::default().resolved(&brand);
        assert_eq!(resolved.name, "SouSou搜搜");
        assert!(resolved.short_description.contains("搜搜"), "{}", resolved.short_description);
        assert!(resolved.description.contains("@sousou_cn"), "{}", resolved.description);
        assert!(resolved.description.contains("SouSou"));
    }

    #[test]
    fn custom_profile_expands_and_clamps_to_telegram_limits() {
        let mut brand = Brand::default();
        brand.name = "星链".into();
        brand.latin = "StarLink".into();
        let profile = BotProfile {
            name: "{品牌}官方机器人".into(),
            short_description: "超长".repeat(120),
            description: "简介 {频道}".into(),
        };
        let resolved = profile.resolved(&brand);
        assert_eq!(resolved.name, "星链官方机器人");
        assert_eq!(resolved.short_description.chars().count(), SHORT_DESCRIPTION_MAX_CHARS);
        assert_eq!(resolved.description, "简介 @sousou_cn");
    }

    #[test]
    fn diff_reports_profile_drift_for_clone_enforcement() {
        let brand = Brand::default();
        let expected = BotProfile::default().resolved(&brand);
        assert!(expected.matches(&expected.clone()));
        let mut tampered = expected.clone();
        tampered.name = "改了名字".into();
        assert_eq!(expected.diff(&tampered), vec!["name"]);
        let mut tampered2 = expected.clone();
        tampered2.short_description = "被改的签名".into();
        assert_eq!(expected.diff(&tampered2), vec!["short_description"]);
    }
}
