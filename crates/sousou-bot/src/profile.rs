//! Bot 资料（Telegram Bot Profile）：**纯模型部分已下沉 `sousou-core::bot_profile`**。
//!
//! 这里只保留依赖 Telegram 的部分：`bot_for_token` / `verify_token` / `fetch_profile` /
//! `push_to_token`，以及 `load(engine, &brand)` 这个 `SearchEngine` 包装
//! （core 不依赖 `sousou-index`，真正读存储的是 `sousou_core::bot_profile::load_from_storage`）。
//!
//! 结构体 / 常量 / 模板展开 / 子 Bot 名称校验全部 re-export 自 core，既有
//! `crate::profile::*` 调用点无需改动；管理后台这类只需要契约的调用方直接用
//! `sousou_core::bot_profile::*`。

use sousou_index::SearchEngine;
use teloxide::payloads::{SetMyDescriptionSetters, SetMyNameSetters, SetMyShortDescriptionSetters};
use teloxide::requests::Requester;
use teloxide::types::Me;
use teloxide::Bot;
use url::Url;

pub use sousou_core::bot_profile::*;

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
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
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

/// 从引擎的存储层读取资料配置（core 侧 `load_from_storage` 的包装，兼容 bot 内既有调用点）。
pub async fn load(engine: &SearchEngine, _brand: &sousou_core::brand::Brand) -> BotProfile {
    load_from_storage(engine.storage.as_ref()).await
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
