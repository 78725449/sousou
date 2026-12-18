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
use teloxide::types::Me;
use teloxide::Bot;
use url::Url;

pub const KEY_PROFILE_NAME: &str = "bot_profile_name";
pub const KEY_PROFILE_SHORT_DESCRIPTION: &str = "bot_profile_short_description";
pub const KEY_PROFILE_DESCRIPTION: &str = "bot_profile_description";

pub const NAME_MAX_CHARS: usize = 64;
pub const SHORT_DESCRIPTION_MAX_CHARS: usize = 120;
pub const DESCRIPTION_MAX_CHARS: usize = 512;
/// 每个用户（来源）最多绑定的子 Bot 数量。
pub const MAX_SUB_BOTS_PER_USER: usize = 3;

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

/// 构造指向配置的 Telegram Bot API 中继（兼容 BOT_API_BASE / TELOXIDE_API_URL）的 Bot 客户端。
/// 主 Bot、后台推送、子 Bot 校验与资料巡检共用这一处，避免各自直连 api.telegram.org。
pub fn bot_for_token(token: &str) -> Bot {
    let bot = Bot::new(token.trim());
    let base = std::env::var("BOT_API_BASE")
        .or_else(|_| std::env::var("TELOXIDE_API_URL"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match base {
        Some(base) => match Url::parse(&base) {
            Ok(url) => bot.set_api_url(url),
            Err(e) => {
                tracing::warn!("Ignoring invalid BOT_API_BASE/TELOXIDE_API_URL: {e}");
                bot
            }
        },
        None => bot,
    }
}

/// `getMe` 校验结果：绑定子 Bot 时确定唯一渠道身份。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BotIdentity {
    pub id: i64,
    pub username: String,
    pub first_name: String,
}

/// 校验 Token 并读取 Bot 身份；失败直接返回可展示原因。
pub async fn verify_token(token: &str) -> Result<BotIdentity, String> {
    if token.trim().is_empty() {
        return Err("Bot Token 不能为空".to_string());
    }
    let bot = bot_for_token(token);
    let me: Me = bot.get_me().await.map_err(|e| format!("getMe: {e}"))?;
    let username = me.username().trim().trim_start_matches('@').to_string();
    if username.is_empty() {
        return Err("该 Bot 没有 @username，请先在 BotFather 设置后再绑定".to_string());
    }
    Ok(BotIdentity {
        id: me.id.0 as i64,
        username,
        first_name: me.first_name.clone(),
    })
}

/// 从 Telegram 读取当前实际资料，用于比对用户是否在 BotFather 侧改掉了名称/简介/描述。
pub async fn fetch_profile(token: &str) -> Result<ResolvedBotProfile, String> {
    let bot = bot_for_token(token);
    let name = bot.get_my_name().await.map_err(|e| format!("getMyName: {e}"))?;
    let short = bot
        .get_my_short_description()
        .await
        .map_err(|e| format!("getMyShortDescription: {e}"))?;
    let desc = bot
        .get_my_description()
        .await
        .map_err(|e| format!("getMyDescription: {e}"))?;
    Ok(ResolvedBotProfile {
        name: name.name,
        short_description: short.short_description,
        description: desc.description,
    })
}

/// 子 Bot 默认名称：`{品牌}助手`（天然包含品牌关键词）。
pub fn default_sub_bot_name(brand: &Brand) -> String {
    clamp_chars(&format!("{}助手", brand.name.trim()), NAME_MAX_CHARS)
}

/// 子 Bot 名称校验：可改，但必须包含当前品牌名或英文品牌名（大小写不敏感）。
pub fn validate_sub_bot_name(raw: &str, brand: &Brand) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Bot 名称不能为空".to_string());
    }
    if name.chars().count() > NAME_MAX_CHARS {
        return Err(format!("Bot 名称最多 {NAME_MAX_CHARS} 个字符"));
    }
    if name.chars().any(|c| c.is_control()) {
        return Err("Bot 名称不能包含控制字符".to_string());
    }
    let lower = name.to_lowercase();
    let keywords: Vec<&str> = [brand.name.trim(), brand.latin.trim()]
        .into_iter()
        .filter(|k| !k.is_empty())
        .collect();
    if !keywords.iter().any(|k| lower.contains(&k.to_lowercase())) {
        return Err(format!(
            "Bot 名称必须包含品牌关键词「{}」或「{}」",
            brand.name.trim(),
            brand.latin.trim()
        ));
    }
    Ok(name.to_string())
}

/// 子 Bot 资料解析：名称取实例自定义名，简介/描述强制沿用平台模板。
pub fn named_profile(profile: &BotProfile, brand: &Brand, name: &str) -> ResolvedBotProfile {
    let mut resolved = profile.resolved(brand);
    resolved.name = clamp_chars(name.trim(), NAME_MAX_CHARS);
    resolved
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

/// 后台保存资料后立即推送到指定 Bot Token（主 Bot 与子 Bot 共用）。
pub async fn push_to_token(token: &str, profile: &ResolvedBotProfile) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("empty bot token".to_string());
    }
    let bot = bot_for_token(token);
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
    fn sub_bot_name_must_include_brand_keyword() {
        let brand = Brand::default();
        assert!(validate_sub_bot_name("搜搜小助手", &brand).is_ok());
        assert!(validate_sub_bot_name("My SouSou Bot", &brand).is_ok());
        let err = validate_sub_bot_name("随便改个名字", &brand).unwrap_err();
        assert!(err.contains("品牌关键词"));
        assert!(validate_sub_bot_name("   ", &brand).is_err());
        assert!(validate_sub_bot_name(&"搜".repeat(65), &brand).is_err());
    }

    #[test]
    fn named_profile_keeps_platform_descriptions() {
        let brand = Brand::default();
        let resolved = named_profile(&BotProfile::default(), &brand, "搜搜小助手");
        assert_eq!(resolved.name, "搜搜小助手");
        assert!(resolved.short_description.contains("搜搜"));
        assert!(resolved.description.contains("@sousou_cn"));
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
