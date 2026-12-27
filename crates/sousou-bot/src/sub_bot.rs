//! 父子 Bot 业务核心：克隆机器人绑定、Token 提取、使用规则与资料守卫。
//!
//! 唯一约束：
//! - 后台「BOT管理 → 添加BOT」只创建/更新**系统级 BOT**（owner_tg_uid = None，受益人=品牌名）；
//! - 用户级克隆 BOT 由根菜单最后一行「克隆机器人」进入（用户克隆 BOT 点击时经 `clone_bot` 深链跳主 BOT `/start` 直达克隆页），在私聊流程中接收 Token 创建，
//!   发送 Token 的 Telegram 用户即 owner_tg_uid / 受益人；
//! - 用户克隆 BOT 在启动与每次工作前校验名称/签名/描述，触发使用规则时立即停用并由该子 Bot 通知用户。

use crate::brand::Brand;
use crate::handlers::{BotRuntimeContext, TgBot};
use crate::profile;
use crate::token_crypto;
use chrono::Utc;
use dashmap::DashMap;
use sousou_core::*;
use sousou_index::SearchEngine;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use teloxide::prelude::*;
use teloxide::types::UserId;
use tracing::warn;

/// 菜单树里的「克隆机器人」内置页 key。
pub const CLONE_BOT_PAGE: &str = "me_clone_bot";
/// 用户克隆 BOT 资料守卫缓存有效期：避免每条更新都调用 Telegram 资料接口。
const PROFILE_GUARD_TTL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindScope {
    /// 后台手动添加的系统级多 BOT：来源/受益人为品牌，不归属任何用户。
    System,
    /// 系统级 BOT 对话中的「克隆机器人」：来源/受益人为发送 Token 的用户。
    UserClone,
}

/// 平台级 BOT 目录（env 主 BOT + DB 系统级 BOT）：平台主 BOT 定位与系统 BOT 冲突校验的唯一来源。
#[derive(Debug, Clone, Default)]
pub struct PlatformBotDirectory {
    /// 克隆入口统一回跳的主 BOT：环境变量首个主 BOT，否则最早创建且启用的系统级 BOT。
    pub main_bot_username: Option<String>,
    /// 平台自营系统级 BOT 用户名（env + DB `owner_tg_uid IS NULL`），禁止被用户克隆或后台重复绑定。
    pub system_usernames: Vec<String>,
}

fn push_unique_username(out: &mut Vec<String>, raw: &str) {
    let username = raw.trim().trim_start_matches('@');
    if username.is_empty()
        || out
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(username))
    {
        return;
    }
    out.push(username.to_string());
}

/// 汇总当前平台系统级 BOT 与主 BOT 目标；所有 BOT 运行时读取同一份目录。
pub fn platform_bot_directory(env_usernames: &[String], instances: &[BotInstance]) -> PlatformBotDirectory {
    let mut system_usernames = Vec::new();
    for username in env_usernames {
        push_unique_username(&mut system_usernames, username);
    }
    let mut db_system_bots: Vec<&BotInstance> = instances
        .iter()
        .filter(|inst| inst.owner_tg_uid.is_none())
        .collect();
    db_system_bots.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| {
                a.bot_username
                    .to_ascii_lowercase()
                    .cmp(&b.bot_username.to_ascii_lowercase())
            })
    });
    for inst in &db_system_bots {
        push_unique_username(&mut system_usernames, &inst.bot_username);
    }
    let main_bot_username = env_usernames
        .iter()
        .map(|u| u.trim().trim_start_matches('@'))
        .find(|u| !u.is_empty())
        .map(str::to_string)
        .or_else(|| {
            db_system_bots
                .iter()
                .filter(|inst| inst.is_active)
                .map(|inst| inst.bot_username.trim().trim_start_matches('@'))
                .find(|u| !u.is_empty())
                .map(str::to_string)
        });
    PlatformBotDirectory {
        main_bot_username,
        system_usernames,
    }
}

#[derive(Debug)]
pub enum BindBotError {
    InvalidToken(String),
    InvalidName(String),
    Encryption(String),
    Conflict(String),
    QuotaExceeded(String),
    ProfileSync(String),
    Storage(String),
}

impl fmt::Display for BindBotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidToken(m)
            | Self::InvalidName(m)
            | Self::Encryption(m)
            | Self::Conflict(m)
            | Self::QuotaExceeded(m)
            | Self::ProfileSync(m)
            | Self::Storage(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for BindBotError {}

impl From<SousouError> for BindBotError {
    fn from(e: SousouError) -> Self {
        Self::Storage(e.to_string())
    }
}

/// 从单独 Token 或整段 @BotFather 消息中提取 Bot Token。
/// 格式：6–16 位数字 `:` 30–64 位 `[A-Za-z0-9_-]`，两侧不能紧邻 Token 字符。
pub fn extract_bot_token(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b':' {
            continue;
        }
        let mut start = i;
        while start > 0 && bytes[start - 1].is_ascii_digit() {
            start -= 1;
        }
        let id_len = i - start;
        if !(6..=16).contains(&id_len) {
            continue;
        }
        if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_' || bytes[start - 1] == b'-') {
            continue;
        }
        let mut end = i + 1;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'-')
        {
            end += 1;
        }
        let secret_len = end - (i + 1);
        if !(30..=64).contains(&secret_len) {
            continue;
        }
        if let Some(token) = text.get(start..end) {
            return Some(token.to_string());
        }
    }
    None
}

/// 克隆机器人使用规则（随绑定结果推送；也可在页面/消息中复用，保证单一文案来源）。
pub fn usage_rules(brand: &Brand) -> String {
    format!(
        "📜 {} 克隆机器人使用规则\n\n1. 机器人共享平台搜索、菜单、收录与钱包能力，请勿修改平台规定的名称（必须包含「{}」）、简介与描述。\n2. 平台会在启动与工作前校验资料；名称/签名/描述被修改或触发使用规则时，将立即停用机器人并由该机器人通知你。\n3. 你是该机器人的来源（受益人），享有该渠道的收益分成；停用期间收益暂停。\n4. 禁止将机器人用于违法、欺诈、侵权、色情或骚扰用途；平台可停用、删除违规机器人并追回违规收益。\n5. 每个用户最多创建 {} 个克隆机器人；机器人 Token 仅由你在本对话中提交，平台加密存储。\n6. 如需 Inline 搜索与选中反馈，请在 @BotFather 为你的机器人设置 `/setinline` 与 `/setinlinefeedback`（建议 100%）；平台无法代改，未开启时 Telegram 不会回传 Inline 选中事件。",
        brand.name,
        brand.name,
        profile::MAX_SUB_BOTS_PER_USER
    )
}

/// 绑定/更新一个 Bot 实例的唯一实现（后台系统 BOT 与对话克隆 BOT 共用）。
///
/// - `BindScope::System`：`owner_tg_uid` 强制为空，受益人按品牌名展示；
/// - `BindScope::UserClone`：`owner_uid` 必填，即消息发送者/受益人；
/// - 资料先推送成功再落库，避免出现未初始化的实例；
/// - `system_usernames` 传入平台主 Bot 用户名，防止把主 Bot 重复绑定。
pub async fn bind_bot_instance(
    engine: &SearchEngine,
    scope: BindScope,
    raw_token: &str,
    raw_name: Option<&str>,
    owner_uid: Option<i64>,
    system_usernames: &[String],
    parent_bot_username: Option<&str>,
) -> std::result::Result<BotInstance, BindBotError> {
    let token = raw_token.trim();
    if token.is_empty() {
        return Err(BindBotError::InvalidToken("Bot Token 不能为空".to_string()));
    }
    // 先加密：未配置 BOT_TOKEN_ENC_KEY 时立即返回明确提示，不发起外部请求。
    let token_cipher = token_crypto::encrypt_token(token).map_err(BindBotError::Encryption)?;
    let identity = profile::verify_token(token)
        .await
        .map_err(|e| BindBotError::InvalidToken(format!("Bot Token 校验失败：{e}")))?;
    let uname = identity.username.trim().trim_start_matches('@').to_ascii_lowercase();
    if system_usernames
        .iter()
        .any(|u| u.trim().trim_start_matches('@').eq_ignore_ascii_case(&uname))
    {
        return Err(BindBotError::Conflict(
            "该 Bot 已是平台系统级主 Bot，不能重复绑定".to_string(),
        ));
    }

    let owner = match scope {
        BindScope::System => None,
        BindScope::UserClone => Some(
            owner_uid
                .filter(|uid| *uid > 0)
                .ok_or_else(|| BindBotError::InvalidToken("无法识别克隆用户".to_string()))?,
        ),
    };
    let parent = match scope {
        BindScope::System => None,
        BindScope::UserClone => {
            let parent = parent_bot_username
                .map(|p| p.trim().trim_start_matches('@').to_ascii_lowercase())
                .filter(|p| !p.is_empty())
                .ok_or_else(|| BindBotError::Conflict("missing parent system bot".to_string()))?;
            if !system_usernames
                .iter()
                .any(|u| u.trim().trim_start_matches('@').eq_ignore_ascii_case(&parent))
            {
                return Err(BindBotError::Conflict("only system bots can create clones".to_string()));
            }
            Some(parent)
        }
    };
    let existing = engine.storage.get_bot_instance(&identity.username).await?;
    if let Some(prev) = &existing {
        match scope {
            BindScope::System => {
                if prev.owner_tg_uid.is_some() {
                    return Err(BindBotError::Conflict(
                        "该 Bot 已被用户克隆，不能再作为系统级 BOT 添加".to_string(),
                    ));
                }
            }
            BindScope::UserClone => match prev.owner_tg_uid {
                None => {
                    return Err(BindBotError::Conflict(
                        "该 Bot 是系统级 BOT，不能在对话中克隆".to_string(),
                    ));
                }
                Some(prev_owner) if Some(prev_owner) != owner => {
                    return Err(BindBotError::Conflict("该 Bot 已被其他用户克隆".to_string()));
                }
                _ => {}
            },
        }
    }
    if let Some(uid) = owner {
        let replacing_same = existing.as_ref().is_some_and(|e| e.owner_tg_uid == Some(uid));
        if !replacing_same {
            let owned = engine
                .storage
                .list_bot_instances()
                .await?
                .into_iter()
                .filter(|i| i.owner_tg_uid == Some(uid))
                .count();
            if owned >= profile::MAX_SUB_BOTS_PER_USER {
                return Err(BindBotError::QuotaExceeded(format!(
                    "每个用户最多创建 {} 个克隆机器人",
                    profile::MAX_SUB_BOTS_PER_USER
                )));
            }
        }
    }

    // 品牌按「BOT → 绑定 → 菜单 → 品牌」解析：系统 BOT 用主菜单品牌；
    // 克隆 BOT 继承父系统 BOT 的菜单品牌。名称校验/默认名/资料模板都取它。
    let brand = match (&scope, &parent) {
        (BindScope::System, _) => sousou_core::brand::primary_brand(engine.storage.as_ref()).await,
        (BindScope::UserClone, Some(parent)) => {
            sousou_core::brand::brand_for_bot(engine.storage.as_ref(), parent).await
        }
        (BindScope::UserClone, None) => sousou_core::brand::primary_brand(engine.storage.as_ref()).await,
    };

    let name = match raw_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => profile::validate_sub_bot_name(name, &brand).map_err(BindBotError::InvalidName)?,
        None => {
            let candidate = existing
                .as_ref()
                .map(|e| e.bot_name.clone())
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| profile::default_sub_bot_name(&brand));
            profile::validate_sub_bot_name(&candidate, &brand).map_err(BindBotError::InvalidName)?
        }
    };

    let global_profile = profile::load(engine, &brand).await;
    let expected = profile::named_profile(&global_profile, &brand, &name);
    profile::push_to_token(token, &expected)
        .await
        .map_err(BindBotError::ProfileSync)?;

    let canonical_username = existing
        .as_ref()
        .map(|e| e.bot_username.clone())
        .unwrap_or_else(|| identity.username.clone());
    let now = Utc::now();
    let mut inst = existing.unwrap_or_else(|| BotInstance {
        bot_username: canonical_username.clone(),
        bot_id: None,
        owner_tg_uid: None,
        bot_name: String::new(),
        token_cipher: String::new(),
        token_masked: String::new(),
        profile_mode: BotProfileMode::FullAccess,
        companion_bot_username: None,
        parent_bot_username: None,
        is_active: true,
        profile_aligned: true,
        profile_drift: Vec::new(),
        revenue_enabled: true,
        last_profile_check_at: None,
        last_seen_at: None,
        total_queries: 0,
        created_at: now,
        updated_at: now,
    });
    inst.bot_username = canonical_username;
    inst.bot_id = Some(identity.id);
    inst.owner_tg_uid = owner.or(inst.owner_tg_uid);
    inst.parent_bot_username = parent;
    inst.bot_name = name;
    inst.token_cipher = token_cipher;
    inst.token_masked = token_crypto::mask_token(token);
    inst.profile_mode = BotProfileMode::FullAccess;
    inst.is_active = true;
    inst.profile_aligned = true;
    inst.profile_drift.clear();
    inst.revenue_enabled = true;
    inst.updated_at = now;
    let saved = engine.storage.upsert_bot_instance(&inst).await?;
    let _ = engine
        .storage
        .set_bot_instance_profile_state(&saved.bot_username, true, &[], true)
        .await;
    // 系统级 BOT：立即用 Token 自动开启 Bot Management Mode（快捷创建克隆机器人所需）。
    if scope == BindScope::System {
        if let Err(e) = crate::managed_bots::enable_management_mode(token).await {
            tracing::warn!(
                "enable Bot Management Mode failed for @{}: {e}",
                saved.bot_username
            );
        }
    }
    Ok(saved)
}

/// 「创建/克隆机器人」页（me_clone_bot）的动态变量：把托管快捷创建、@BotFather、
/// 命令快捷链接与当前 Bot 都做成可点击 HTML 链接（页面模板 `body_vars::me_clone_bot` 为唯一文案来源）。
pub fn clone_bot_page_vars(bot_username: &str) -> std::collections::BTreeMap<&'static str, String> {
    let username = bot_username.trim().trim_start_matches('@');
    let username = if username.is_empty() { "bot" } else { username };
    let mut vars = std::collections::BTreeMap::new();
    // Telegram Managed Bots 快捷创建：https://t.me/newbot/{manager_bot_username}/{new_username}
    vars.insert(
        "快捷创建",
        format!("<a href=\"https://t.me/newbot/{username}/bot\">点击此处</a>"),
    );
    vars.insert(
        "BotFather链接",
        "<a href=\"https://t.me/BotFather\">@BotFather</a>".to_string(),
    );
    vars.insert(
        "新建机器人命令",
        "<a href=\"https://t.me/BotFather?start=newbot\">/newbot</a>".to_string(),
    );
    vars.insert(
        "当前Bot链接",
        format!("<a href=\"https://t.me/{username}\">@{username}</a>"),
    );
    vars.insert(
        "头像命令",
        "<a href=\"https://t.me/BotFather?start=setuserpic\">/setuserpic</a>".to_string(),
    );
    vars
}

/// 「克隆机器人」页面 HTML（与 `body_vars::me_clone_bot` 模板单一来源）。
pub fn clone_prompt_text(_brand: &Brand, bot_username: &str) -> String {
    format!("请按页面说明在 @BotFather 创建机器人，并把 BotFather 发来的消息转发到 @{} 当前对话完成绑定。", bot_username.trim_start_matches('@'))
}

pub fn looks_like_bot_token_submission(text: &str, forwarded: bool) -> bool {
    let trimmed = text.trim();
    let Some(token) = extract_bot_token(trimmed) else {
        return false;
    };
    if forwarded || trimmed == token {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.contains("use this token") || lower.contains("http api") || lower.contains("keep your token")
}

/// 克隆成功回执（HTML）；`rules_pushed` 表示使用规则是否已通过该子 Bot 私聊送达。
pub fn clone_success_text(brand: &Brand, inst: &BotInstance, rules_pushed: bool) -> String {
    let uname = crate::view_support::escape_html(&inst.bot_username);
    let bname = crate::view_support::escape_html(&inst.bot_name);
    let owner = inst.owner_tg_uid.unwrap_or(0);
    let rules_note = if rules_pushed {
        "📜 使用规则已通过该机器人推送到你的 Telegram。".to_string()
    } else {
        format!(
            "👉 请打开 <a href=\"https://t.me/{uname}\">@{uname}</a> 并发送 /start 接收使用规则；规则也在下方附上。"
        )
    };
    format!(
        "✅ <b>克隆机器人已创建</b>\n\n🤖 <a href=\"https://t.me/{uname}\">@{uname}</a>\n🏷 名称：{bname}\n📝 简介与描述已按平台模板初始化\n💰 受益人：<code>{owner}</code>（渠道收益分成归你）\n{rules_note}\n\n{}",
        crate::view_support::escape_html(&usage_rules(brand))
    )
}

/// 活跃时间节流：同一 BOT 最多每 60 秒写一次 last_seen_at，避免每条更新都写库。
const LAST_SEEN_TOUCH_TTL: Duration = Duration::from_secs(60);
static LAST_SEEN_TOUCH: LazyLock<DashMap<String, Instant>> = LazyLock::new(DashMap::new);

pub async fn touch_bot_activity(ctx: &BotRuntimeContext) {
    let uname = ctx.endpoint.username.to_ascii_lowercase();
    let now = Instant::now();
    if let Some(last) = LAST_SEEN_TOUCH.get(&uname) {
        if now.duration_since(*last) < LAST_SEEN_TOUCH_TTL {
            return;
        }
    }
    LAST_SEEN_TOUCH.insert(uname, now);
    let _ = ctx
        .engine
        .storage
        .touch_bot_instance_last_seen(&ctx.endpoint.username)
        .await;
}

fn token_fingerprint(token: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    token.hash(&mut hasher);
    hasher.finish()
}

static PROFILE_GUARD_CACHE: LazyLock<DashMap<String, (u64, Instant)>> = LazyLock::new(DashMap::new);

/// 用户克隆 BOT 的资料守卫：启动（force=true）与每次工作入口（缓存 30s）调用。
/// - 仅对 `ctx.owner_tg_uid.is_some()` 的用户克隆 BOT 生效；系统级 BOT 直接放行；
/// - 校验名称必须包含品牌关键词，且实际 name / short_description / description 与平台模板一致；
/// - 触发规则：立即 `is_active=false`、`profile_aligned=false`、`revenue_enabled=false`，
///   并用当前子 Bot 向 owner 推送消息；返回 false 表示本次更新不得继续处理。
pub async fn guard_user_bot_profile(bot: &TgBot, ctx: &BotRuntimeContext, force: bool) -> bool {
    let Some(owner) = ctx.owner_tg_uid else {
        return true;
    };
    let uname = ctx.endpoint.username.clone();
    let inst = match ctx.engine.storage.get_bot_instance(&uname).await {
        Ok(Some(inst)) => inst,
        Ok(None) => return false,
        Err(e) => {
            warn!("profile guard @{uname}: load instance failed: {e}");
            return true;
        }
    };
    if !inst.is_active {
        return false;
    }
    let fp = token_fingerprint(&ctx.endpoint.token);
    if !force {
        if let Some(entry) = PROFILE_GUARD_CACHE.get(&uname) {
            let (cached_fp, at) = *entry;
            if cached_fp == fp && at.elapsed() < PROFILE_GUARD_TTL {
                return true;
            }
        }
    }

    // 品牌取 ctx 里已解析好的值（`live_ctx` 按「BOT → 绑定 → 菜单 → 品牌」刷新）。
    let brand = ctx.brand.clone();
    let global_profile = profile::load(&ctx.engine, &brand).await;
    let name_valid = profile::validate_sub_bot_name(&inst.bot_name, &brand);
    let expected = profile::named_profile(
        &global_profile,
        &brand,
        name_valid.as_deref().unwrap_or(&inst.bot_name),
    );
    let actual = match profile::fetch_profile(&ctx.endpoint.token).await {
        Ok(actual) => actual,
        Err(e) => {
            // 网络/Telegram 暂时失败不能误判为违规；放行并留待下一次校验。
            warn!("profile guard @{uname}: fetch profile failed: {e}");
            return true;
        }
    };
    let mut drift: Vec<String> = Vec::new();
    if name_valid.is_err() {
        drift.push("name".to_string());
    }
    for field in expected.diff(&actual) {
        if !drift.iter().any(|f| f == field) {
            drift.push(field.to_string());
        }
    }
    if drift.is_empty() {
        PROFILE_GUARD_CACHE.insert(uname, (fp, Instant::now()));
        if !inst.profile_aligned || !inst.revenue_enabled {
            let _ = ctx
                .engine
                .storage
                .set_bot_instance_profile_state(&inst.bot_username, true, &[], true)
                .await;
        }
        return true;
    }

    PROFILE_GUARD_CACHE.remove(&uname);
    let _ = ctx.engine.storage.set_bot_instance_active(&inst.bot_username, false).await;
    let _ = ctx
        .engine
        .storage
        .set_bot_instance_profile_state(&inst.bot_username, false, &drift, false)
        .await;
    let rules_msg = format!(
        "⚠️ 检测到机器人 @{} 的名称/签名/描述已被修改（{}），触发机器人使用规则。\n该机器人已停用，渠道收益已暂停。\n请恢复平台规定的名称与资料后联系管理员重新启用。",
        inst.bot_username,
        drift.join(" / ")
    );
    if let Err(e) = bot.send_message(UserId(owner as u64), rules_msg).await {
        warn!("profile guard @{uname}: notify owner {owner} failed: {e}");
    }
    warn!("profile guard @{uname}: disabled due to profile drift: {}", drift.join(","));
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_token_from_plain_and_botfather_message() {
        let token = "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw";
        assert_eq!(extract_bot_token(token), Some(token.to_string()));
        let msg = format!("Done! Use this token to access the HTTP API:\n{token}\nKeep your token secure.");
        assert_eq!(extract_bot_token(&msg), Some(token.to_string()));
        assert_eq!(extract_bot_token("abc"), None);
        assert_eq!(extract_bot_token("123:short"), None);
    }

    #[test]
    fn clone_page_links_and_token_submission_detection() {
        let vars = clone_bot_page_vars("sousou_bot");
        assert!(vars.get("快捷创建").unwrap().contains("https://t.me/newbot/sousou_bot/bot"));
        assert!(vars.get("快捷创建").unwrap().contains("点击此处"));
        assert!(vars.get("BotFather链接").unwrap().contains("https://t.me/BotFather"));
        assert!(vars.get("新建机器人命令").unwrap().contains("https://t.me/BotFather?start=newbot"));
        assert!(vars.get("当前Bot链接").unwrap().contains("https://t.me/sousou_bot"));
        assert!(vars.get("头像命令").unwrap().contains("https://t.me/BotFather?start=setuserpic"));

        let token = "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw";
        assert!(looks_like_bot_token_submission(token, false));
        let botfather = format!("Use this token to access the HTTP API:\n{token}\nKeep your token secure.");
        assert!(looks_like_bot_token_submission(&botfather, false));
        assert!(looks_like_bot_token_submission("anything", true) == false);
        assert!(!looks_like_bot_token_submission("普通搜索词", false));
    }

    #[test]
    fn rules_include_brand_and_limit() {
        let rules = usage_rules(&Brand::default());
        assert!(rules.contains("搜搜"));
        assert!(rules.contains(&profile::MAX_SUB_BOTS_PER_USER.to_string()));
        assert!(rules.contains("/setinlinefeedback"));
    }

    #[test]
    fn platform_directory_prefers_env_main_and_earliest_active_system_bot() {
        use chrono::{Duration, Utc};
        let now = Utc::now();
        let inst = |username: &str, owner: Option<i64>, created: chrono::DateTime<Utc>, active: bool| {
            BotInstance {
                bot_username: username.to_string(),
                bot_id: Some(1),
                owner_tg_uid: owner,
                bot_name: username.to_string(),
                token_cipher: "v1:x".to_string(),
                token_masked: "1:***".to_string(),
                profile_mode: BotProfileMode::FullAccess,
                companion_bot_username: None,
                parent_bot_username: None,
                is_active: active,
                profile_aligned: true,
                profile_drift: Vec::new(),
                revenue_enabled: true,
                last_profile_check_at: None,
                last_seen_at: None,
                total_queries: 0,
                created_at: created,
                updated_at: created,
            }
        };
        let instances = vec![
            inst("clone_a", Some(11), now, true),
            inst("system_late", None, now, true),
            inst("system_early", None, now - Duration::days(2), true),
            inst("system_paused", None, now - Duration::days(5), false),
        ];
        let env = vec!["env_main".to_string()];
        let dir = platform_bot_directory(&env, &instances);
        assert_eq!(dir.main_bot_username.as_deref(), Some("env_main"));
        assert!(dir.system_usernames.iter().any(|u| u == "env_main"));
        assert!(dir.system_usernames.iter().any(|u| u == "system_early"));
        assert!(!dir.system_usernames.iter().any(|u| u == "clone_a"));
        assert_eq!(
            dir.system_usernames
                .iter()
                .filter(|u| u.starts_with("system_"))
                .count(),
            3,
            "all DB system bots are reserved, including paused ones"
        );

        let dir_db_only = platform_bot_directory(&[], &instances);
        assert_eq!(dir_db_only.main_bot_username.as_deref(), Some("system_early"));
    }
}
