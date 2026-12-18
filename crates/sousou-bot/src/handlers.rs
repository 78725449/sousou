use crate::input::{InputKind, PendingInput, PendingInputs, INPUT_TTL};
use crate::menu::*;
use crate::page_view::PageView;
use crate::pages::*;
use crate::render::{clean_title, escape_html, query_token, render_search_page, PageContext};
use chrono::Utc;
use sousou_algo::SafetySentinel;
use sousou_core::*;
use sousou_crawler::SnowballTarget;
use sousou_index::SearchEngine;
use std::sync::Arc;
use teloxide::{
    adaptors::{throttle::Limits, Throttle},
    payloads::{
        AnswerInlineQuerySetters, EditMessageTextSetters,
        SendMessageSetters, SetChatMenuButtonSetters, SetMyCommandsSetters,
    },
    prelude::*,
    sugar::request::RequestLinkPreviewExt,
    types::{
        BotCommandScope, ChatPermissions, ChatMemberUpdated, ChosenInlineResult, InlineKeyboardButton,
        KeyboardButton, KeyboardMarkup, UserId, InlineKeyboardMarkup, InlineQueryResult,
        InlineQueryResultArticle, InlineQueryResultsButton,
        InlineQueryResultsButtonKind, InputMessageContent, InputMessageContentText, MenuButton,
        MessageId, ParseMode, ReplyParameters, WebAppInfo,
    },
};

/// Every bot goes through teloxide's throttle adaptor, which queues sends to stay inside
/// Telegram's documented limits (about 1 msg/s per chat, 20 msg/min per group, ~30 msg/s
/// overall) instead of running into 429s.
pub type TgBot = Throttle<Bot>;

/// PageView → Telegram 适配器出口。渲染失败时给出可恢复的提示，不让点击静默失败。
fn page_parts(page: PageView) -> (String, InlineKeyboardMarkup) {
    match page.into_telegram() {
        Ok(parts) => parts,
        Err(err) => {
            warn!("page view rejected: {err}");
            (
                "页面暂时无法显示，请返回 /start 重试。".to_string(),
                InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()),
            )
        }
    }
}



const GROUP_CARD_REFRESH: Duration = Duration::from_secs(6 * 3600);
use url::Url;
use tokio::sync::watch;
use tokio::time::Duration;
use tracing::{info, warn};


#[derive(Clone)]
pub struct BotRuntimeContext {
    pub endpoint: BotEndpointConfig,
    pub engine: Arc<SearchEngine>,
    pub group_prefixes: Vec<String>,
    pub public_base_url: Option<String>,
    pub withdraw_min_cents: i64,
    pub payment: Option<Arc<sousou_payments::PaymentService>>,
    /// 统一输入态：等待用户下一条消息的会话（充值/收录/举报等）。
    pub inputs: Arc<PendingInputs>,
    /// Last time each public group's card was refreshed from live chat activity.
    pub group_card_seen: Arc<dashmap::DashMap<i64, std::time::Instant>>,
    /// Bot 自身数字 ID（启动时 getMe 缓存），写入搜索任务台账。
    pub bot_id: i64,
    /// 品牌配置（品牌名、官方频道、备用号），所有页面文案统一取这里。
    pub brand: crate::brand::Brand,
    /// 用户克隆 BOT 的受益人/所有者；系统级 BOT 与环境变量主 BOT 为 None。
    pub owner_tg_uid: Option<i64>,
}

/// ReplyKeyboardMarkup 主菜单（与 SOSO 实测底栏一致）：按稳定 key → label 单一声明，发送与解析共用。
/// 按钮被点击时 Telegram 只是把 label 当普通文本发回来，因此必须用同一来源反查能力。
pub const REPLY_KEYBOARD: &[(&str, &str, &str)] = &[
    ("home", "🏠 首页", "nav.start"),
    ("discover", "🧭 发现", "discover.categories"),
    ("me", "👤 我的", "me.overview"),
];

pub const INPUT_FIELD_PLACEHOLDER: &str = "🔍 输入关键词搜索...";

pub fn reply_keyboard_action(text: &str) -> Option<&'static str> {
    let t = text.trim();
    REPLY_KEYBOARD
        .iter()
        .find(|(_, label, _)| *label == t)
        .map(|(_, _, capability)| *capability)
}

pub fn reply_keyboard_markup() -> KeyboardMarkup {
    KeyboardMarkup::new(vec![
        REPLY_KEYBOARD
            .iter()
            .map(|(_, label, _)| KeyboardButton::new(*label))
            .collect::<Vec<_>>(),
    ])
    .resize_keyboard()
    .persistent()
    .input_field_placeholder(INPUT_FIELD_PLACEHOLDER)
}

/// 每个更新入口先取当前品牌快照：后台「系统设置 → 品牌配置」保存后无需重启 Bot。
pub(crate) fn live_ctx(mut ctx: BotRuntimeContext) -> BotRuntimeContext {
    ctx.brand = crate::brand::current();
    ctx
}

/// 子 Bot 同步周期：定时从 `bot_instances` 读取启用实例，动态拉起/停止 polling。
const SUB_BOT_SYNC_INTERVAL: Duration = Duration::from_secs(20);
/// 子 Bot 资料巡检周期：发现用户经 BotFather 改掉名称/简介/描述后暂停收益并通知。
const SUB_BOT_PROFILE_SWEEP_INTERVAL: Duration = Duration::from_secs(600);

#[derive(Clone)]
struct SubBotHandle {
    stop: watch::Sender<bool>,
    /// token_cipher 指纹：Token 被替换时重启该实例。
    fingerprint: String,
}

struct BotLaunchSpec {
    bot: TgBot,
    endpoint: BotEndpointConfig,
    bot_id: i64,
    brand: crate::brand::Brand,
    bot_profile: crate::profile::ResolvedBotProfile,
    engine: Arc<SearchEngine>,
    group_prefixes: Vec<String>,
    public_base_url: Option<String>,
    withdraw_min_cents: i64,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    shutdown: watch::Receiver<bool>,
    /// 仅平台自营 Bot 下发 MiniApp 菜单按钮；用户子 Bot 的 Token 由用户掌握，不能作为平台身份签名源。
    bind_webapp_menu: bool,
    /// 用户克隆 BOT 的受益人；系统级/环境变量 BOT 为 None。
    owner_tg_uid: Option<i64>,
}

/// 主 Bot（env 配置）与用户子 Bot（DB 实例）共用的唯一启动器：
/// 同一 dispatcher / handler / 菜单 / 页面 / 搜索引擎，只替换渠道身份与资料。
async fn launch_bot_runtime(spec: BotLaunchSpec) {
    let BotLaunchSpec {
        bot,
        endpoint,
        bot_id,
        brand,
        bot_profile,
        engine,
        group_prefixes,
        public_base_url,
        withdraw_min_cents,
        payment,
        mut shutdown,
        bind_webapp_menu,
        owner_tg_uid,
    } = spec;
    let uname = endpoint.username.clone();
    info!("Launching Telegram Bot @{} (mode={:?})", uname, endpoint.profile_mode);
    let bot_id = if bot_id > 0 {
        bot_id
    } else {
        bot.get_me().await.map(|m| m.id.0 as i64).unwrap_or(0)
    };
    let ctx = BotRuntimeContext {
        endpoint: endpoint.clone(),
        engine: engine.clone(),
        group_prefixes,
        public_base_url: public_base_url.clone(),
        withdraw_min_cents,
        payment,
        inputs: Arc::new(PendingInputs::new()),
        group_card_seen: Arc::new(dashmap::DashMap::new()),
        bot_id,
        brand: brand.clone(),
        owner_tg_uid,
    };

    if owner_tg_uid.is_some() {
        // 用户克隆 BOT：资料归用户维护，平台只校验；违规立即停用并通知，不在启动时覆盖。
        if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, true).await {
            tracing::warn!("sub-bot @{uname} disabled by profile guard at startup");
            return;
        }
        configure_bot_commands(&bot, &brand).await;
    } else {
        configure_bot_profile(&bot, &brand, &bot_profile, &endpoint.token).await;
    }

    if bind_webapp_menu {
        if let Some(base) = public_base_url {
            if base.starts_with("https://") {
                let feed_url_str = format!("{}/feed", base.trim_end_matches('/'));
                if let Ok(parsed_url) = Url::parse(&feed_url_str) {
                    let menu_btn = MenuButton::WebApp {
                        text: ctx.brand.menu_button_text(),
                        web_app: WebAppInfo { url: parsed_url },
                    };
                    match bot.set_chat_menu_button().menu_button(menu_btn).await {
                        Ok(_) => info!("Bound Telegram Mini App MenuButton -> {feed_url_str} on @{uname}"),
                        Err(e) => warn!("Failed to bind Mini App MenuButton on @{uname}: {e}"),
                    }
                }
            }
        }
    }

    // 通用出站任务调度器（延迟删除等），与 Bot 消息处理解耦。
    let job_rx = shutdown.clone();
    crate::jobs::spawn_worker(bot.clone(), engine.clone(), uname.clone(), job_rx);

    let handler = dptree::entry()
        .branch(Update::filter_message().endpoint(handle_message))
        .branch(Update::filter_callback_query().endpoint(crate::callbacks::handle_callback))
        .branch(Update::filter_inline_query().endpoint(handle_inline_query))
        .branch(Update::filter_chosen_inline_result().endpoint(handle_chosen_inline_result))
        .branch(Update::filter_my_chat_member().endpoint(handle_my_chat_member));

    let mut dispatcher = Dispatcher::builder(bot, handler)
        .dependencies(dptree::deps![ctx])
        .build();

    let token = dispatcher.shutdown_token();
    tokio::spawn(async move {
        let _ = shutdown.changed().await;
        let _ = token.shutdown();
    });

    dispatcher.dispatch().await;
}

/// Runs env-configured main bots plus DB-backed user sub-bots concurrently,
/// all backed by the same unified SearchEngine, menu tree and wallet ledger.
pub struct MultiBotOrchestrator {
    config: AppConfig,
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
}

impl MultiBotOrchestrator {
    pub fn new(
        config: AppConfig,
        engine: Arc<SearchEngine>,
        payment: Option<Arc<sousou_payments::PaymentService>>,
    ) -> Self {
        Self { config, engine, payment }
    }

    pub fn spawn_all(&self, shutdown: watch::Receiver<bool>) {
        if self.config.bot_endpoints.is_empty() {
            info!("No TELOXIDE_TOKEN / BOT_MATRIX_CONFIG configured; Telegram main Bots idle (sub-Bots still supervised)");
        }

        for ep in &self.config.bot_endpoints {
            let bot: TgBot = crate::profile::bot_for_token(&ep.token).throttle(Limits::default());
            let ep = ep.clone();
            let engine = self.engine.clone();
            let group_prefixes = self.config.group_search_prefixes.clone();
            let public_base_url = self.config.public_base_url.clone();
            let withdraw_min_cents = self.config.withdraw_min_cents;
            let payment = self.payment.clone();
            let rx = shutdown.clone();

            tokio::spawn(async move {
                let brand = crate::brand::load(&engine).await;
                let bot_profile = crate::profile::load(&engine, &brand).await.resolved(&brand);
                launch_bot_runtime(BotLaunchSpec {
                    bot,
                    endpoint: ep,
                    bot_id: 0,
                    brand,
                    bot_profile,
                    engine,
                    group_prefixes,
                    public_base_url,
                    withdraw_min_cents,
                    payment,
                    shutdown: rx,
                    bind_webapp_menu: true,
                    owner_tg_uid: None,
                })
                .await;
            });
        }

        self.spawn_sub_bot_supervisor(shutdown);
    }

    fn spawn_sub_bot_supervisor(&self, mut shutdown: watch::Receiver<bool>) {
        let engine = self.engine.clone();
        let payment = self.payment.clone();
        let group_prefixes = self.config.group_search_prefixes.clone();
        let public_base_url = self.config.public_base_url.clone();
        let withdraw_min_cents = self.config.withdraw_min_cents;

        tokio::spawn(async move {
            let handles: Arc<dashmap::DashMap<String, SubBotHandle>> = Arc::new(dashmap::DashMap::new());
            let mut sync_ticker = tokio::time::interval(SUB_BOT_SYNC_INTERVAL);
            sync_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let sweep_start = tokio::time::Instant::now() + SUB_BOT_PROFILE_SWEEP_INTERVAL;
            let mut sweep_ticker = tokio::time::interval_at(sweep_start, SUB_BOT_PROFILE_SWEEP_INTERVAL);
            sweep_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = sync_ticker.tick() => {
                        sync_sub_bot_instances(
                            &handles,
                            &engine,
                            &payment,
                            &group_prefixes,
                            &public_base_url,
                            withdraw_min_cents,
                        ).await;
                    }
                    _ = sweep_ticker.tick() => {
                        sweep_sub_bot_profiles(&handles, &engine).await;
                    }
                }
            }
            for entry in handles.iter() {
                let _ = entry.value().stop.send(true);
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
async fn sync_sub_bot_instances(
    handles: &Arc<dashmap::DashMap<String, SubBotHandle>>,
    engine: &Arc<SearchEngine>,
    payment: &Option<Arc<sousou_payments::PaymentService>>,
    group_prefixes: &[String],
    public_base_url: &Option<String>,
    withdraw_min_cents: i64,
) {
    let instances = match engine.storage.list_bot_instances().await {
        Ok(rows) => rows,
        Err(e) => {
            warn!("sub-bot supervisor: list_bot_instances failed: {e}");
            return;
        }
    };
    let active: std::collections::HashMap<String, BotInstance> = instances
        .into_iter()
        .filter(|i| i.is_active)
        .map(|i| (i.bot_username.clone(), i))
        .collect();

    // 1) 停掉已禁用 / 被删除 / Token 已更换的实例。
    let running: Vec<String> = handles.iter().map(|e| e.key().clone()).collect();
    for key in running {
        let stop = match active.get(&key) {
            None => true,
            Some(inst) => handles
                .get(&key)
                .map(|h| h.fingerprint != inst.token_cipher)
                .unwrap_or(false),
        };
        if stop {
            if let Some((_, handle)) = handles.remove(&key) {
                let _ = handle.stop.send(true);
                info!("Stopped sub-bot @{key}");
            }
        }
    }

    if active.is_empty() {
        return;
    }
    let brand = crate::brand::load(engine).await;
    let global_profile = crate::profile::load(engine, &brand).await;

    // 2) 拉起新增 / 重启后的实例；与主 Bot 共用同一套 launch_bot_runtime。
    for (key, inst) in active {
        if handles.contains_key(&key) {
            continue;
        }
        let token = match crate::token_crypto::decrypt_token(&inst.token_cipher) {
            Ok(token) => token,
            Err(e) => {
                warn!("sub-bot @{key}: token decrypt failed: {e}");
                continue;
            }
        };
        let (stop_tx, stop_rx) = watch::channel(false);
        handles.insert(
            key.clone(),
            SubBotHandle {
                stop: stop_tx,
                fingerprint: inst.token_cipher.clone(),
            },
        );
        let expected = crate::profile::named_profile(&global_profile, &brand, &inst.bot_name);
        let bot = crate::profile::bot_for_token(&token).throttle(Limits::default());
        let endpoint = BotEndpointConfig {
            token,
            username: inst.bot_username.clone(),
            profile_mode: inst.profile_mode,
            companion_bot_username: inst.companion_bot_username.clone(),
        };
        tokio::spawn(launch_bot_runtime(BotLaunchSpec {
            bot,
            endpoint,
            bot_id: inst.bot_id.unwrap_or(0),
            brand: brand.clone(),
            bot_profile: expected,
            engine: engine.clone(),
            group_prefixes: group_prefixes.to_vec(),
            public_base_url: public_base_url.clone(),
            withdraw_min_cents,
            payment: payment.clone(),
            shutdown: stop_rx,
            bind_webapp_menu: false,
            owner_tg_uid: inst.owner_tg_uid,
        }));
        info!("Started sub-bot @{key} (owner={:?})", inst.owner_tg_uid);
    }
}

/// 资料巡检：只对当前 active 实例读取 Telegram 实际资料并与平台期望比对。
/// 网络失败不误判为漂移；发现漂移则置 `profile_aligned=false`、`revenue_enabled=false`，
/// 并仅在同一次“对齐 -> 漂移”转换时通知绑定人；恢复一致后自动重新启用。
async fn sweep_sub_bot_profiles(handles: &Arc<dashmap::DashMap<String, SubBotHandle>>, engine: &Arc<SearchEngine>) {
    let instances = match engine.storage.list_bot_instances().await {
        Ok(rows) => rows,
        Err(e) => {
            warn!("sub-bot profile sweep: list failed: {e}");
            return;
        }
    };
    if instances.is_empty() {
        return;
    }
    let brand = crate::brand::load(engine).await;
    let global_profile = crate::profile::load(engine, &brand).await;

    for inst in instances.into_iter().filter(|i| i.is_active) {
        if !handles.contains_key(&inst.bot_username) {
            continue;
        }
        let token = match crate::token_crypto::decrypt_token(&inst.token_cipher) {
            Ok(token) => token,
            Err(_) => continue,
        };
        let name_valid = crate::profile::validate_sub_bot_name(&inst.bot_name, &brand);
        let expected = crate::profile::named_profile(
            &global_profile,
            &brand,
            name_valid.as_deref().unwrap_or(&inst.bot_name),
        );
        let actual = match crate::profile::fetch_profile(&token).await {
            Ok(actual) => actual,
            Err(e) => {
                warn!("sub-bot @{} profile fetch failed: {e}", inst.bot_username);
                continue;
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
        let aligned = drift.is_empty();
        let revenue_enabled = aligned;
        if aligned == inst.profile_aligned && revenue_enabled == inst.revenue_enabled {
            continue;
        }
        let _ = engine
            .storage
            .set_bot_instance_profile_state(
                &inst.bot_username,
                aligned,
                &drift,
                revenue_enabled,
            )
            .await;
        if aligned {
            info!("sub-bot @{} profile realigned; revenue restored", inst.bot_username);
        } else {
            warn!(
                "sub-bot @{} profile drift detected: {}",
                inst.bot_username,
                drift.join(",")
            );
            if inst.profile_aligned {
                if let Some(owner) = inst.owner_tg_uid.filter(|uid| *uid > 0) {
                    let bot = crate::profile::bot_for_token(&token);
                    let fields = drift.join(" / ");
                    let text = format!(
                        "⚠️ 检测到机器人 @{} 的资料与平台要求不一致（{}）。\n请在 @BotFather 恢复包含品牌关键词的名称，并同步平台简介/描述；重新对齐前将暂停推广收益相关能力。",
                        inst.bot_username, fields
                    );
                    if let Err(e) = bot.send_message(UserId(owner as u64), text).await {
                        warn!("notify sub-bot owner {owner} failed: {e}");
                    }
                }
            }
        }
    }
}

/// 系统级 BOT 对话中的「克隆机器人」Token 接收流程：删除含 Token 的消息、校验并初始化子 Bot。
async fn clone_bot_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    user_id: i64,
    raw_text: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    if ctx.owner_tg_uid.is_some() {
        bot.send_message(msg.chat.id, "仅系统级 BOT 可以创建克隆机器人。").await?;
        return Ok(());
    }
    // 安全：先删除含 Token 的用户消息（失败不阻塞流程）。
    let _ = bot.delete_message(msg.chat.id, msg.id).await;
    let Some(token) = crate::sub_bot::extract_bot_token(raw_text) else {
        let prompt = crate::sub_bot::clone_prompt_text(&ctx.brand);
        if let Ok(sent) = bot
            .send_message(msg.chat.id, prompt)
            .parse_mode(ParseMode::Html)
            .await
        {
            ctx.inputs.set(
                user_id,
                PendingInput::new(InputKind::CloneBotToken, msg.chat.id.0, sent.id.0),
            );
        }
        return Ok(());
    };

    let system_usernames = vec![ctx.endpoint.username.clone()];
    match crate::sub_bot::bind_bot_instance(
        &ctx.engine,
        crate::sub_bot::BindScope::UserClone,
        &token,
        None,
        Some(user_id),
        &system_usernames,
    )
    .await
    {
        Ok(inst) => {
            // 通过子 Bot 向受益人推送使用规则（best-effort；失败则在系统 BOT 回执里附上全文）。
            let rules = crate::sub_bot::usage_rules(&ctx.brand);
            let child_bot = crate::profile::bot_for_token(&token);
            let pushed = child_bot
                .send_message(UserId(user_id as u64), &rules)
                .await
                .is_ok();
            let reply = crate::sub_bot::clone_success_text(&ctx.brand, &inst, pushed);
            let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
            if let Ok(url) = format!("https://t.me/{}", inst.bot_username).parse() {
                rows.push(vec![InlineKeyboardButton::url("🤖 打开机器人", url)]);
            }
            bot.send_message(msg.chat.id, reply)
                .parse_mode(ParseMode::Html)
                .disable_link_preview(true)
                .reply_markup(InlineKeyboardMarkup::new(rows))
                .await?;
            if !pushed {
                bot.send_message(msg.chat.id, rules).await?;
            }
        }
        Err(err) => {
            let fail = format!(
                "❌ 克隆失败：{err}\n\n请重新发送有效的 Bot Token，或发送 /cancel 取消。"
            );
            if let Ok(sent) = bot.send_message(msg.chat.id, fail).await {
                ctx.inputs.set(
                    user_id,
                    PendingInput::new(InputKind::CloneBotToken, msg.chat.id.0, sent.id.0),
                );
            }
        }
    }
    Ok(())
}

async fn handle_message(
    bot: TgBot,
    msg: Message,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    // 用户克隆 BOT 工作中第一步：校验名称/签名/描述，违规立即停用并通知受益人。
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let is_group = msg.chat.is_group() || msg.chat.is_supergroup();
    // 群事件去重：Telegram 重投同一消息时不重复触发搜索/欢迎/验证。
    if is_group {
        let key = format!("msg:{}", msg.id.0);
        let fresh = ctx
            .engine
            .storage
            .mark_group_event_once(&ctx.endpoint.username, msg.chat.id.0, &key)
            .await
            .unwrap_or(true);
        if !fresh {
            return Ok(());
        }
    }

    // R-23 group modules: shield words / captcha / welcome.
    if is_group {
        if crate::group_modules::handle_group_message(&bot, &ctx, &msg).await? {
            return Ok(());
        }
    }

    let Some(raw_text) = msg.text() else {
        return Ok(());
    };
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let uid = msg.from.as_ref().map(|u| u.id.0 as i64);

    // 群内忽略规则（含命令）：bot / 匿名管理员 / 转发 / via_bot / 编辑消息。
    if is_group {
        let is_bot_sender = msg.from.as_ref().map(|u| u.is_bot).unwrap_or(true);
        if uid.is_none()
            || is_bot_sender
            || msg.sender_chat.is_some()
            || msg.forward_origin().is_some()
            || msg.via_bot.is_some()
            || msg.edit_date().is_some()
        {
            return Ok(());
        }
    }

    let group_search_cmd = if is_group { parse_group_search_command(trimmed) } else { None };

    // 群内搜索门禁（/s /so 命令与普通消息共用同一套门禁）。
    if is_group && (!trimmed.starts_with('/') || group_search_cmd.is_some()) {
        let Some(uid_value) = uid else {
            return Ok(());
        };
        let gs = ctx
            .engine
            .storage
            .get_group_settings(msg.chat.id.0)
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        if !gs.search_enabled {
            if group_search_cmd.is_some() {
                bot.send_message(msg.chat.id, "🔒 群内搜索未开启，群主或管理员可发送 /config 开启。").await?;
            }
            return Ok(());
        }
        let candidate = if let Some(q) = &group_search_cmd {
            q.clone()
        } else if gs.trigger_mode == "prefix" {
            match ctx
                .group_prefixes
                .iter()
                .find_map(|p| trimmed.strip_prefix(p))
            {
                Some(rest) if !rest.trim().is_empty() => rest.trim().to_string(),
                _ => return Ok(()),
            }
        } else if gs.trigger_mode == "off" {
            return Ok(());
        } else {
            trimmed.to_string()
        };
        if gs.search_max_units > 0 && search_text_units(&candidate) > gs.search_max_units as usize {
            let exempt = gs.admin_exempt && is_chat_admin(&bot, msg.chat.id, uid_value).await;
            if !exempt {
                // 超长关键词：能删就删原消息，否则静默忽略。
                let _ = bot.delete_message(msg.chat.id, msg.id).await;
                return Ok(());
            }
        }
        let user_recent = ctx
            .engine
            .storage
            .count_recent_search_tasks_by_user(uid_value, Some(msg.chat.id.0), 60)
            .await
            .unwrap_or(0);
        if gs.search_rate_per_user_min > 0
            && user_recent >= gs.search_rate_per_user_min as i64
        {
            let exempt = gs.admin_exempt && is_chat_admin(&bot, msg.chat.id, uid_value).await;
            if !exempt {
                return Ok(());
            }
        }
        let chat_recent = ctx
            .engine
            .storage
            .count_recent_search_tasks_by_chat(msg.chat.id.0, 60)
            .await
            .unwrap_or(0);
        if gs.search_rate_per_chat_min > 0 && chat_recent >= gs.search_rate_per_chat_min as i64 {
            return Ok(());
        }
    }

    // 统一输入态（PendingInput）：等待用户下一条消息完成输入。
    if !is_group {
        if let Some(user_id) = uid {
            if command_args(trimmed, "/cancel").is_some() {
                if let Some(input) = ctx.inputs.take(user_id) {
                    let ack = match input.kind {
                        InputKind::RechargeAmount => "已取消充值。",
                        InputKind::SubmitTarget => "已取消收录申请。",
                        InputKind::ReportTarget => "已取消举报。",
                        InputKind::WithdrawRequest => "已取消提现申请。",
                        InputKind::CloneBotToken => "已取消克隆机器人。",
                    };
                    if bot
                        .edit_message_text(msg.chat.id, MessageId(input.prompt_id), ack)
                        .await
                        .is_err()
                    {
                        bot.send_message(msg.chat.id, ack).await?;
                    }
                    return Ok(());
                }
            }
            if !trimmed.starts_with('/') {
                if let Some(input) = ctx.inputs.get(user_id) {
                    if input.is_expired(INPUT_TTL) {
                        ctx.inputs.remove(user_id);
                    } else if input.chat_id == msg.chat.id.0 {
                        match input.kind {
                            InputKind::SubmitTarget => {
                                ctx.inputs.remove(user_id);
                                return submit_target_flow(&bot, &ctx, &msg, user_id, trimmed).await;
                            }
                            InputKind::ReportTarget => {
                                ctx.inputs.remove(user_id);
                                return report_flow(&bot, &ctx, &msg, user_id, trimmed).await;
                            }
                            InputKind::CloneBotToken => {
                                ctx.inputs.remove(user_id);
                                return clone_bot_flow(&bot, &ctx, &msg, user_id, trimmed).await;
                            }
                            InputKind::WithdrawRequest => {
                                ctx.inputs.remove(user_id);
                                return withdraw_flow(&bot, &ctx, &msg, user_id, trimmed).await;
                            }
                            InputKind::RechargeAmount => {
                                let prompt_id = input.prompt_id;
                                let is_reply = msg
                                    .reply_to_message()
                                    .map(|m| m.id.0 == prompt_id)
                                    .unwrap_or(false);
                                if parse_recharge_amount(trimmed).is_some() || is_reply {
                                    let Some(payment) = &ctx.payment else {
                                        ctx.inputs.remove(user_id);
                                        bot.send_message(msg.chat.id, "当前实例未配置在线支付。").await?;
                                        return Ok(());
                                    };
                                    let Some(cents) = parse_recharge_amount(trimmed) else {
                                        bot.send_message(
                                            msg.chat.id,
                                            "⚠️ 金额格式不正确，请输入数字，例如 <code>12.5</code>；发 /cancel 取消。",
                                        )
                                        .parse_mode(ParseMode::Html)
                                        .await?;
                                        return Ok(());
                                    };
                                    if cents < payment.settings().min_cents || cents > payment.settings().max_cents {
                                        bot.send_message(
                                            msg.chat.id,
                                            format!(
                                                "⚠️ 单笔充值金额需在 ${:.2} – ${:.2} 之间，请重新输入或发 /cancel 取消。",
                                                payment.settings().min_cents as f64 / 100.0,
                                                payment.settings().max_cents as f64 / 100.0
                                            ),
                                        )
                                        .parse_mode(ParseMode::Html)
                                        .await?;
                                        return Ok(());
                                    }
                                    ctx.inputs.remove(user_id);
                                    send_recharge_order(
                                        &bot,
                                        payment,
                                        msg.chat.id,
                                        user_id,
                                        cents,
                                        Some(MessageId(prompt_id)),
                                    )
                                    .await?;
                                    return Ok(());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Opportunistically index a public group's card while the bot is active in it, at most
    // once per GROUP_CARD_REFRESH per group (privacy-off bots see every message) and only
    // if the group allows it. The member count comes from the API, not a placeholder.
    if is_group {
        if let Some(uname) = msg.chat.username() {
            let due = ctx
                .group_card_seen
                .get(&msg.chat.id.0)
                .map(|t| t.elapsed() >= GROUP_CARD_REFRESH)
                .unwrap_or(true);
            if due {
                ctx.group_card_seen.insert(msg.chat.id.0, std::time::Instant::now());
                let allowed = ctx
                    .engine
                    .storage
                    .get_group_settings(msg.chat.id.0)
                    .await
                    .ok()
                    .flatten()
                    .map(|g| g.allow_public_index)
                    .unwrap_or(true);
                if allowed {
                    let members = bot.get_chat_member_count(msg.chat.id).await.unwrap_or(0);
                    let peer = TgPeer {
                        id: msg.chat.id.0,
                        username: Some(uname.to_string()),
                        invite_hash: None,
                        peer_type: "group".to_string(),
                        title: msg.chat.title().unwrap_or(uname).to_string(),
                        about: String::new(),
                        member_count: members.min(i32::MAX as u32) as i32,
                        online_count: 0,
                        avg_views: 0.0,
                        active_posters_ratio: 0.1,
                        tgcred_score: 0.25,
                        impersonation_risk: false,
                        is_nsfw: false,
                        simhash: 0,
                        status: "active".to_string(),
                        tier: "E".to_string(),
                        tier_since: Some(chrono::Utc::now()),
                        quality_score: 0.5,
                        resident_account_id: None,
                        last_crawled_msg_id: msg.id.0,
                        last_message_at: Some(Utc::now()),
                        updated_at: Utc::now(),
                    };
                    let _ = ctx.engine.ingest_peer(peer).await;
                }
            }
        }
    }

    // ReplyKeyboardMarkup 按钮：Telegram 仅发送按钮文案（普通消息），这里用同一声明反查能力。
    if !is_group {
        if let Some(capability) = reply_keyboard_action(trimmed) {
            let user_id = uid.unwrap_or(0);
            let name = user_label(&msg);
            let page = match capability {
                "nav.start" => start_page(&ctx).await,
                "discover.categories" => render_discover_categories(&ctx).await,
                "me.overview" => match try_render_tree_page(&ctx, user_id, &name, "me_overview").await {
                    Some(page) => page,
                    None => render_me_overview(&ctx, user_id, &name).await,
                },
                _ => start_page(&ctx).await,
            };
            let (text, kb) = page_parts(page);
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .disable_link_preview(true)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
    }

    // Command Routing（按命令名匹配，兼容 /cmd@bot 形式）
    if let Some(args) = command_args(trimmed, "/start") {
        // Deep-link payload: t.me/<bot>?start=<payload> arrives as "/start <payload>".
        let payload = args.split_whitespace().next().unwrap_or("");
        if let Some(token) = payload.strip_prefix("q_") {
            match ctx.engine.storage.get_query_token(token).await.ok().flatten() {
                Some(query) if !is_group => {
                    send_search(&bot, &ctx, msg.chat.id, &query, uid, &user_label(&msg), None).await?;
                    return Ok(());
                }
                _ => {}
            }
        }
        if is_group {
            // "/start@bot add" after the user picked this group from a startgroup link;
            // onboarding itself happens in the my_chat_member handler.
            return Ok(());
        }
        let (welcome, kb) = page_parts(start_page(&ctx).await);
        bot.send_message(msg.chat.id, welcome)
            .parse_mode(ParseMode::Html)
            .reply_markup(kb)
            .await?;
        // SOSO 同款第二条提示消息：携带 ReplyKeyboardMarkup（首页 / 发现 / 我的）与输入框占位符。
        let hint = crate::menu::start_hint_text(&ctx).await;
        let _ = bot
            .send_message(msg.chat.id, hint)
            .reply_markup(reply_keyboard_markup())
            .await;
        return Ok(());
    }

    // SOSO /help：进入可编排的「帮助」树节点（与菜单按钮同一页面）。
    if command_args(trimmed, "/help").is_some() {
        if !is_group {
            if let Some(user_id) = uid {
                let name = user_label(&msg);
                let page = match try_render_tree_page(&ctx, user_id, &name, "help").await {
                    Some(page) => page,
                    None => render_help_home(&ctx).await,
                };
                let (text, kb) = page_parts(page);
                bot.send_message(msg.chat.id, text)
                    .parse_mode(ParseMode::Html)
                    .reply_markup(kb)
                    .await?;
            }
        }
        return Ok(());
    }

    // SOSO 私聊快捷命令：只做能力入口，不承载业务实现。
    if !is_group {
        if command_args(trimmed, "/hotkeys").is_some() {
            let (text, kb) = page_parts(render_hot_page(&ctx, HotWindow::DEFAULT).await);
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
        if command_args(trimmed, "/rank").is_some() {
            let (text, kb) = page_parts(render_rank_overview(&ctx).await);
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
        if command_args(trimmed, "/invite").is_some() {
            let Some(user_id) = uid else {
                return Ok(());
            };
            let (text, kb) = page_parts(render_me_invite(&ctx, user_id, "a:nav.start").await);
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
    }

    if let Some(arg) = command_args(trimmed, "/report") {
        let body = arg.trim();
        if body.is_empty() {
            if is_group {
                bot.send_message(msg.chat.id, "🚨 用法：<code>/report @违规频道名 举报原因</code>")
                    .parse_mode(ParseMode::Html)
                    .await?;
            } else if let Some(user_id) = uid {
                ctx.inputs.prune(INPUT_TTL);
                ctx.inputs.set(
                    user_id,
                    PendingInput::new(InputKind::ReportTarget, msg.chat.id.0, msg.id.0),
                );
                bot.send_message(
                    msg.chat.id,
                    "🚨 请直接发送举报内容：<code>@违规频道名 举报原因</code>；发 /cancel 取消。",
                )
                .parse_mode(ParseMode::Html)
                .await?;
            }
            return Ok(());
        }
        if let Some(user_id) = uid {
            return report_flow(&bot, &ctx, &msg, user_id, body).await;
        }
        return Ok(());
    }
    if let Some(arg) = command_args(trimmed, "/submit") {
        let target_str = arg.trim();
        if target_str.is_empty() {
            if is_group {
                return submit_target_flow(&bot, &ctx, &msg, uid.unwrap_or(0), "").await;
            }
            if let Some(user_id) = uid {
                ctx.inputs.prune(INPUT_TTL);
                ctx.inputs.set(
                    user_id,
                    PendingInput::new(InputKind::SubmitTarget, msg.chat.id.0, msg.id.0),
                );
                bot.send_message(
                    msg.chat.id,
                    "📥 请直接发送要收录的群组/频道 <code>@username</code> 或 <code>https://t.me/...</code>；发 /cancel 取消。",
                )
                .parse_mode(ParseMode::Html)
                .await?;
            }
            return Ok(());
        }
        return submit_target_flow(&bot, &ctx, &msg, uid.unwrap_or(0), target_str).await;
    }
    if let Some(arg) = command_args(trimmed, "/recharge") {
        let Some(user_id) = uid else {
            return Ok(());
        };
        if is_group {
            bot.send_message(msg.chat.id, "🔒 请私聊机器人发送 /recharge 充值推广金。")
                .await?;
            return Ok(());
        }
        let Some(payment) = &ctx.payment else {
            bot.send_message(msg.chat.id, "⚠️ 当前实例未配置在线支付，请联系管理员手动充值。")
                .await?;
            return Ok(());
        };
        let min_usdt = payment.settings().min_cents as f64 / 100.0;
        let max_usdt = payment.settings().max_cents as f64 / 100.0;
        let arg = arg.trim();
        if arg.is_empty() {
            bot.send_message(
                msg.chat.id,
                format!(
                    "💳 <b>推广金充值</b>\n<code>/recharge 金额USDT</code>\n例：<code>/recharge 10</code>\n\n• 支持 {} / {}\n• 单笔 ${:.2} – ${:.2}\n• 支付成功后自动到账，可在「我的」菜单查看余额",
                    payment.provider().token().to_uppercase(),
                    payment.provider().network(),
                    min_usdt,
                    max_usdt
                ),
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        }
        let Some(cents) = parse_recharge_amount(arg) else {
            bot.send_message(
                msg.chat.id,
                "⚠️ 金额格式不正确，请发送如 <code>/recharge 12.5</code> 或 <code>/recharge 20 USDT</code>。",
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        };
        if cents < payment.settings().min_cents || cents > payment.settings().max_cents {
            bot.send_message(
                msg.chat.id,
                format!(
                    "⚠️ 单笔充值金额需在 ${:.2} – ${:.2} 之间。",
                    min_usdt, max_usdt
                ),
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        }
        send_recharge_order(&bot, payment, msg.chat.id, user_id, cents, None).await?;
        return Ok(());
    }

    if command_args(trimmed, "/config").is_some() && is_group {
        let Some(user_id) = uid else {
            return Ok(());
        };
        if !is_chat_admin(&bot, msg.chat.id, user_id).await {
            bot.send_message(msg.chat.id, "🔒 只有群主或管理员可以修改本群设置。")
                .reply_parameters(ReplyParameters::new(msg.id))
                .await?;
            return Ok(());
        }
        let current = ensure_group_settings(&bot, &ctx, &msg.chat, Some(user_id)).await;
        let (text, kb) = page_parts(render_group_config_page(&ctx, &current));
        bot.send_message(msg.chat.id, text)
            .parse_mode(ParseMode::Html)
            .reply_markup(kb)
            .await?;
        return Ok(());
    }

    if command_args(trimmed, "/verify").is_some() {
        bot.send_message(msg.chat.id, "请回到群内点击「我不是机器人」验证按钮完成验证。").await?;
        return Ok(());
    }
    if command_args(trimmed, "/mygroup").is_some() && is_group {
        let Some(user_id) = uid else {
            return Ok(());
        };
        let text = match ctx.engine.storage.get_group_settings(msg.chat.id.0).await.ok().flatten() {
            Some(gs) => format!(
                "👥 <b>{}</b>\n群内搜索：{}\n触发方式：{}\n关键词上限：{} 单位\n限速：{} / {} 次/分",
                html_escape(&gs.chat_title),
                if gs.search_enabled { "开启" } else { "关闭" },
                if gs.trigger_mode == "all" { "所有消息" } else { "前缀" },
                gs.search_max_units,
                gs.search_rate_per_user_min,
                gs.search_rate_per_chat_min
            ),
            None => "本群尚未配置群管设置。".to_string(),
        };
        if bot
            .send_message(ChatId(user_id), text)
            .parse_mode(ParseMode::Html)
            .await
            .is_err()
        {
            bot.send_message(msg.chat.id, format!("👥 {} 的群资料已私聊发送。", msg.chat.title().unwrap_or("本群"))).await?;
        }
        return Ok(());
    }
    if is_group {
        if let Some(user_id) = uid {
            if handle_group_admin_command(&bot, &ctx, &msg, user_id).await? {
                return Ok(());
            }
        }
    }

    // 斜杠命令统一兜底：已登记的 Planned 能力统一渲染 planned_page（不再各自写“即将上线”），
    // 未识别的命令不再落入搜索；旧 maotan 命令已从注册表删除。
    if trimmed.starts_with('/') && group_search_cmd.is_none() {
        let name = command_head(trimmed).trim_start_matches('/').to_ascii_lowercase();
        if name == "cancel" {
            if !is_group {
                bot.send_message(msg.chat.id, "当前没有可取消的操作。").await?;
            }
            return Ok(());
        }
        if let Some(spec) = crate::commands::find(&name) {
            if let Some(page) = crate::capabilities::planned_page(spec.capability) {
                let allowed = if is_group && spec.scope == crate::commands::CommandScope::GroupAdmin {
                    match uid {
                        Some(u) => is_chat_admin(&bot, msg.chat.id, u).await,
                        None => false,
                    }
                } else {
                    true
                };
                if allowed && spec.published {
                    let (text, kb) = page_parts(page);
                    bot.send_message(msg.chat.id, text)
                        .parse_mode(ParseMode::Html)
                        .reply_markup(kb)
                        .await?;
                }
            } else if !is_group && spec.published && spec.capability == "help.home" && name == "help" {
                // /help 已在上方分支处理。
            } else if !is_group && spec.published {
                // Ready 能力但无独立命令分支：回到对应菜单入口。
                let (text, kb) = page_parts(start_page(&ctx).await);
                bot.send_message(msg.chat.id, text)
                    .parse_mode(ParseMode::Html)
                    .reply_markup(kb)
                    .await?;
            }
        } else if !is_group {
            bot.send_message(
                msg.chat.id,
                "未识别的命令，发送 /start 查看菜单或直接发送关键词搜索。",
            )
            .await?;
        }
        return Ok(());
    }

    // Group trigger filtering + anti-flood auto-delete scheduling
    let mut query_text = trimmed.to_string();
    let mut auto_delete_secs = 0u32;

    if is_group {
        let gset = ctx
            .engine
            .storage
            .get_group_settings(msg.chat.id.0)
            .await
            .ok()
            .flatten();
        let mode = gset
            .as_ref()
            .map(|g| g.trigger_mode.as_str())
            .unwrap_or("prefix");
        auto_delete_secs = gset.as_ref().map(|g| g.auto_delete_secs).unwrap_or(60);
        if gset.as_ref().is_some_and(|g| !g.search_enabled) {
            return Ok(());
        }

        if let Some(q) = group_search_cmd {
            query_text = q;
        } else if mode == "off" {
            return Ok(());
        } else if mode == "prefix" {
            let matched = ctx
                .group_prefixes
                .iter()
                .find_map(|p| trimmed.strip_prefix(p));
            let Some(stripped) = matched else {
                return Ok(());
            };
            query_text = stripped.trim().to_string();
            if query_text.is_empty() {
                return Ok(());
            }
        }
    }

    let group = is_group.then_some((msg.chat.id.0, msg.id, auto_delete_secs));
    send_search(&bot, &ctx, msg.chat.id, &query_text, uid, &user_label(&msg), group).await?;
    Ok(())
}

/// `/s 关键词` / `/so 关键词` / `/search 关键词`：群内显式搜索命令。
fn parse_group_search_command(text: &str) -> Option<String> {
    for prefix in ["/s", "/so", "/search"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            if rest.is_empty() {
                continue;
            }
            let first = rest.chars().next().unwrap_or(' ');
            if first.is_whitespace() {
                let q = rest.trim();
                if !q.is_empty() {
                    return Some(q.to_string());
                }
            } else if first == '@' {
                if let Some((_, q)) = rest.split_once(char::is_whitespace) {
                    let q = q.trim();
                    if !q.is_empty() {
                        return Some(q.to_string());
                    }
                }
            }
        }
    }
    None
}

/// 取命令头（去掉参数和 @bot 后缀），例如 `/start@my_bot` → `/start`。
fn command_head(text: &str) -> &str {
    text.split_whitespace()
        .next()
        .unwrap_or("")
        .split('@')
        .next()
        .unwrap_or("")
}

/// 精确匹配命令名并返回参数部分；不匹配返回 None。
fn command_args<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let head = text.split_whitespace().next()?;
    let cmd = head.split('@').next().unwrap_or(head);
    cmd.eq_ignore_ascii_case(name).then(|| text[head.len()..].trim())
}

/// 管理命令目标：优先回复消息的作者，其次第一个数字参数（用户 ID）。
fn command_target(msg: &Message, args: &str) -> Option<i64> {
    if let Some(reply) = msg.reply_to_message() {
        if let Some(user) = reply.from.as_ref() {
            if !user.is_bot {
                return Some(user.id.0 as i64);
            }
        }
    }
    args.split_whitespace().next().and_then(|s| s.parse::<i64>().ok())
}

fn warn_store_key(chat_id: i64) -> String {
    format!("group_warns:{}", chat_id)
}

/// 群管治理命令：/warn /unwarn /warns /mute /unmute /ban /unban /kick /del。
async fn handle_group_admin_command(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
) -> std::result::Result<bool, teloxide::RequestError> {
    let Some(text) = msg.text() else {
        return Ok(false);
    };
    let trimmed = text.trim();
    if !trimmed.starts_with('/') {
        return Ok(false);
    }
    let first = trimmed.split_whitespace().next().unwrap_or("");
    let cmd = first.split('@').next().unwrap_or(first).to_ascii_lowercase();
    let is_mod = matches!(
        cmd.as_str(),
        "/warn" | "/unwarn" | "/warns" | "/mute" | "/unmute" | "/ban" | "/unban" | "/kick" | "/del"
    );
    if !is_mod {
        return Ok(false);
    }
    let args = trimmed.splitn(2, char::is_whitespace).nth(1).unwrap_or("").trim();
    let is_admin = is_chat_admin(bot, msg.chat.id, uid).await;
    if !is_admin && cmd != "/warns" {
        bot.send_message(msg.chat.id, "🔒 只有群主或管理员可以使用该管理命令。").await?;
        return Ok(true);
    }
    if cmd == "/del" {
        let Some(reply) = msg.reply_to_message() else {
            bot.send_message(msg.chat.id, "🗑 请回复要删除的消息后发送 /del。").await?;
            return Ok(true);
        };
        let _ = bot.delete_message(msg.chat.id, reply.id).await;
        let _ = bot.delete_message(msg.chat.id, msg.id).await;
        return Ok(true);
    }
    if cmd == "/warns" {
        let target = command_target(msg, args).unwrap_or(uid);
        let warns = ctx
            .engine
            .storage
            .get_setting(&warn_store_key(msg.chat.id.0))
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| serde_json::json!({}));
        let count = warns
            .get(target.to_string())
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        bot.send_message(msg.chat.id, format!("📋 用户 {} 当前警告次数：{}", target, count)).await?;
        return Ok(true);
    }
    let Some(target) = command_target(msg, args) else {
        bot.send_message(
            msg.chat.id,
            format!("请回复目标消息或提供用户数字 ID 后使用 {}。", cmd),
        )
        .await?;
        return Ok(true);
    };
    let mut reply = String::new();
    match cmd.as_str() {
        "/warn" => {
            let key = warn_store_key(msg.chat.id.0);
            let mut warns = ctx
                .engine
                .storage
                .get_setting(&key)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| serde_json::json!({}));
            if !warns.is_object() {
                warns = serde_json::json!({});
            }
            let count = warns.get(target.to_string()).and_then(|v| v.as_i64()).unwrap_or(0) + 1;
            warns[target.to_string()] = serde_json::json!(count);
            let _ = ctx.engine.storage.put_setting(&key, &warns).await;
            reply = format!("⚠️ 已警告用户 {}（累计 {} 次）", target, count);
        }
        "/unwarn" => {
            let key = warn_store_key(msg.chat.id.0);
            let mut warns = ctx
                .engine
                .storage
                .get_setting(&key)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| serde_json::json!({}));
            if let Some(obj) = warns.as_object_mut() {
                obj.remove(&target.to_string());
                let _ = ctx.engine.storage.put_setting(&key, &warns).await;
            }
            reply = format!("✅ 已清除用户 {} 的警告记录", target);
        }
        "/mute" => {
            let _ = bot
                .restrict_chat_member(msg.chat.id, UserId(target as u64), ChatPermissions::empty())
                .await;
            reply = format!("🔇 已禁言用户 {}", target);
        }
        "/unmute" => {
            let _ = bot
                .restrict_chat_member(msg.chat.id, UserId(target as u64), ChatPermissions::all())
                .await;
            reply = format!("🔊 已解除用户 {} 的禁言", target);
        }
        "/ban" => {
            let _ = bot.ban_chat_member(msg.chat.id, UserId(target as u64)).await;
            reply = format!("🚫 已封禁用户 {}", target);
        }
        "/unban" => {
            let _ = bot.unban_chat_member(msg.chat.id, UserId(target as u64)).await;
            reply = format!("✅ 已解封用户 {}", target);
        }
        "/kick" => {
            let _ = bot.ban_chat_member(msg.chat.id, UserId(target as u64)).await;
            let _ = bot.unban_chat_member(msg.chat.id, UserId(target as u64)).await;
            reply = format!("👢 已踢出用户 {}", target);
        }
        _ => {}
    }
    let _ = ctx
        .engine
        .storage
        .append_audit_log(
            "group.moderation",
            &format!("{}:{}", msg.chat.id.0, target),
            &serde_json::json!({ "actor": uid, "action": cmd, "target": target, "chat_id": msg.chat.id.0 }),
        )
        .await;
    if !reply.is_empty() {
        bot.send_message(msg.chat.id, reply).await?;
    }
    Ok(true)
}
fn user_label(msg: &Message) -> String {
    msg.from
        .as_ref()
        .map(|u| match &u.username {
            Some(uname) => format!("@{uname}"),
            None => u.full_name(),
        })
        .unwrap_or_default()
}

/// 关键词长度单位：半角 ASCII 按 1，全角/其他字符按 2（与 itboy 门禁口径一致）。
fn search_text_units(text: &str) -> usize {
    text.chars()
        .map(|c| if (c as u32) <= 0x7F { 1 } else { 2 })
        .sum()
}

/// Runs a search and posts the first result page. In groups the reply quotes the
/// question, is sent silently and is removed after `auto_delete_secs`.
async fn send_search(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat_id: ChatId,
    query_text: &str,
    uid: Option<i64>,
    user_name: &str,
    group: Option<(i64, MessageId, u32)>,
) -> std::result::Result<(), teloxide::RequestError> {
    let started = std::time::Instant::now();
    let base_token = query_token(query_text);
    let chat_title = if group.is_some() {
        ctx.engine
            .storage
            .get_group_settings(chat_id.0)
            .await
            .ok()
            .flatten()
            .map(|g| g.chat_title)
            .unwrap_or_default()
    } else {
        "私聊".to_string()
    };
    let task = ctx
        .engine
        .storage
        .create_search_task(&SearchTask {
            query_token: base_token.clone(),
            source_kind: if group.is_some() { "bot_group" } else { "bot_private" }.to_string(),
            bot_id: ctx.bot_id,
            bot_username: ctx.endpoint.username.clone(),
            chat_id: chat_id.0,
            chat_title,
            source_group_id: group.map(|g| g.0),
            tg_user_id: uid,
            user_name: user_name.to_string(),
            keyword: query_text.to_string(),
            filters: serde_json::json!({
                "sort": "relevance",
                "page_size": 8,
                "minor_filter": false,
            }),
            status: "running".to_string(),
            aggregation_state: "not_needed".to_string(),
            ..Default::default()
        })
        .await
        .ok();
    let qid = if let Some(t) = &task {
        let unique = format!("{base_token}-{}", t.id);
        if let Err(e) = ctx.engine.storage.set_search_task_token(t.id, &unique).await {
            warn!("could not persist unique query token: {e}");
        }
        unique
    } else {
        base_token
    };
    if let Err(e) = ctx.engine.storage.put_query_token(&qid, query_text).await {
        warn!("could not persist query token: {e}");
    }

    let req = SearchRequest {
        raw_query: query_text.to_string(),
        category_filter: None,
        video_filter: VideoSubFilter::All,
        facets: Default::default(),
        branch_filter: None,
        minor_filter: false,
        sort_mode: SortMode::Relevance,
        page: 1,
        page_size: 8,
        tg_user_id: uid,
        source_group_id: group.map(|(gid, _, _)| gid),
        bot_profile: ctx.endpoint.profile_mode,
        explain: false,
        record_search_log: true,
    };

    // 聚合搜索（Bot / MiniApp 同一实现）：
    // 自有结果（含广告）已填满一页 → 立即返回，第三方任务后台继续补后续页；
    // 不足一页 → 等待第三方任务完成（失败由 worker 重试一次），再重跑一次纳入 G 档线索；
    // 超时/失败 → 仅返回自有结果，任务继续后台执行。
    let mut search_result = ctx.engine.search(req.clone()).await;
    if let Ok(resp) = &search_result {
        let stid = task.as_ref().map(|t| t.id);
        if let Some(ctid) = sousou_crawler::collection::start_search_aggregation(
            ctx.engine.storage.as_ref(),
            query_text,
            stid,
        )
        .await
        {
            let filled = resp.hits.len() + usize::from(resp.top_ad.is_some()) >= req.page_size;
            if !filled {
                let state = sousou_crawler::collection::wait_for_keyword_task(
                    ctx.engine.storage.as_ref(),
                    ctid,
                    sousou_crawler::collection::aggregation_wait_timeout(),
                )
                .await;
                if state == "done" {
                    if let Ok(fresh) = ctx.engine.search(req.clone()).await {
                        search_result = Ok(fresh);
                    }
                }
                let agg_state = match state {
                    "done" => "done",
                    "failed" => "failed",
                    "timeout" => "queued",
                    _ => "not_needed",
                };
                if let Some(id) = stid {
                    let _ = ctx
                        .engine
                        .storage
                        .link_search_task_collection(id, Some(ctid), agg_state)
                        .await;
                }
            }
        }
    }

    match search_result {
        Ok(resp) => {
            let (html, kb) = page_parts(render_search_page(
                &resp,
                &req,
                &qid,
                ctx.endpoint.companion_bot_username.as_deref(),
                if group.is_some() { PageContext::Group } else { PageContext::Private },
            ));
            let mut send = bot
                .send_message(chat_id, html)
                .parse_mode(ParseMode::Html)
                .disable_link_preview(true)
                .reply_markup(kb);
            if let Some((_, question_id, _)) = group {
                send = send.reply_parameters(ReplyParameters::new(question_id)).disable_notification(true);
            }
            let sent = match send.await {
                Ok(sent) => sent,
                Err(e) => {
                    if let Some(t) = &task {
                        let _ = ctx
                            .engine
                            .storage
                            .complete_search_task(
                                t.id,
                                "failed",
                                resp.hits.len() as i32,
                                started.elapsed().as_millis() as i64,
                                None,
                                &e.to_string(),
                            )
                            .await;
                    }
                    return Err(e);
                }
            };

            if let Some(t) = &task {
                let _ = ctx
                    .engine
                    .storage
                    .complete_search_task(
                        t.id,
                        "done",
                        resp.hits.len() as i32,
                        started.elapsed().as_millis() as i64,
                        Some(sent.id.0),
                        "",
                    )
                    .await;
            }

            // 群内自动清理改由持久化出站任务执行（重启不丢、遵守租约）。
            if let Some((_, _, auto_delete_secs)) = group.filter(|g| g.2 > 0) {
                crate::jobs::enqueue_delete_message(
                    ctx,
                    chat_id.0,
                    sent.id.0,
                    auto_delete_secs,
                    task.as_ref().map(|t| t.id),
                )
                .await;
            }
        }
        Err(SousouError::SafetyBlocked(_)) => {
            if let Some(t) = &task {
                let _ = ctx
                    .engine
                    .storage
                    .complete_search_task(
                        t.id,
                        "failed",
                        0,
                        started.elapsed().as_millis() as i64,
                        None,
                        "safety_blocked",
                    )
                    .await;
            }
            bot.send_message(chat_id, "⛔ 查询包含平台违禁红线词汇，已拦截。").await?;
        }
        Err(e) => {
            warn!("Search execution error: {e}");
            if let Some(t) = &task {
                let _ = ctx
                    .engine
                    .storage
                    .complete_search_task(
                        t.id,
                        "failed",
                        0,
                        started.elapsed().as_millis() as i64,
                        None,
                        &e.to_string(),
                    )
                    .await;
            }
        }
    }
    Ok(())
}

/// True when `user_id` is the creator or an administrator of the chat.
pub(crate) async fn is_chat_admin(bot: &TgBot, chat_id: ChatId, user_id: i64) -> bool {
    bot.get_chat_member(chat_id, UserId(user_id as u64))
        .await
        .map(|m| m.is_privileged())
        .unwrap_or(false)
}

/// The group's creator, who receives the search revenue share. Falls back to `fallback`
/// (an admin who acted) when Telegram hides the creator.
async fn resolve_group_owner(bot: &TgBot, chat_id: ChatId, fallback: Option<i64>) -> Option<i64> {
    if let Ok(admins) = bot.get_chat_administrators(chat_id).await {
        if let Some(owner) = admins.iter().find(|m| m.is_owner()) {
            return Some(owner.user.id.0 as i64);
        }
    }
    fallback
}

/// Loads the group's settings, creating them on first use, and re-binds the revenue
/// owner to the actual creator if the stored owner is no longer an admin (e.g. rows
/// claimed by an arbitrary member before ownership was verified).
async fn ensure_group_settings(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat: &teloxide::types::Chat,
    acting_admin: Option<i64>,
) -> GroupSettings {
    let existing = ctx.engine.storage.get_group_settings(chat.id.0).await.ok().flatten();
    let owner_still_valid = match &existing {
        Some(gs) => is_chat_admin(bot, chat.id, gs.owner_tg_uid).await,
        None => false,
    };
    let mut gs = existing.unwrap_or(GroupSettings {
        chat_id: chat.id.0,
        chat_title: chat.title().unwrap_or("Group").to_string(),
        chat_username: chat.username().map(str::to_string),
        owner_tg_uid: 0,
        trigger_mode: "prefix".to_string(),
        auto_delete_secs: 60,
        allow_public_index: chat.username().is_some(),
        safe_mode: false,
        ..Default::default()
    });
    if !owner_still_valid {
        if let Some(owner) = resolve_group_owner(bot, chat.id, acting_admin).await {
            gs.owner_tg_uid = owner;
        }
    }
    gs.chat_title = chat.title().unwrap_or(&gs.chat_title).to_string();
    gs.chat_type = if chat.is_channel() { "channel".to_string() } else { "group".to_string() };
    if gs.owner_tg_uid != 0 {
        let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
    }
    gs
}

/// Fires when the bot itself is added to or removed from a chat.
async fn handle_my_chat_member(
    bot: TgBot,
    upd: ChatMemberUpdated,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let chat = &upd.chat;
    let is_channel = chat.is_channel();
    if !(chat.is_group() || chat.is_supergroup() || is_channel) {
        return Ok(());
    }
    let joined = upd.new_chat_member.is_present() && !upd.old_chat_member.is_present();
    let left = !upd.new_chat_member.is_present() && upd.old_chat_member.is_present();
    // Telegram also sends my_chat_member when the bot is promoted/demoted; keep this
    // flag in sync so the Mini App can enforce the "bot must be an admin" precondition.
    let bot_admin = upd.new_chat_member.is_present() && upd.new_chat_member.is_privileged();
    if left {
        if let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(chat.id.0).await {
            gs.trigger_mode = "off".to_string();
            gs.bot_is_admin = false;
            let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
        }
        info!("@{} was removed from group {}", ctx.endpoint.username, chat.id.0);
        return Ok(());
    }
    let adder = upd.from.id.0 as i64;
    let adder_is_admin = is_chat_admin(&bot, chat.id, adder).await;
    let mut gs = ensure_group_settings(&bot, &ctx, chat, adder_is_admin.then_some(adder)).await;
    if gs.bot_is_admin != bot_admin {
        gs.bot_is_admin = bot_admin;
        let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
    }
    if !joined {
        return Ok(());
    }
    if is_channel {
        // 频道只记录归属（供 Miniapp「我的群频道」与后台使用），不发送群欢迎语。
        info!("@{} joined channel {} (owner {})", ctx.endpoint.username, chat.id.0, gs.owner_tg_uid);
        return Ok(());
    }
    if gs.trigger_mode == "off" {
        gs.trigger_mode = "prefix".to_string();
        let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
    }
    info!("@{} joined group {} (owner {})", ctx.endpoint.username, chat.id.0, gs.owner_tg_uid);
    let prefixes = ctx.group_prefixes.iter().map(|p| p.trim()).collect::<Vec<_>>().join(" / ");
    let owner_line = if gs.owner_tg_uid != 0 {
        "搜索分成自动记到群主账户，群主可在「我的」菜单查看。".to_string()
    } else {
        "群主或管理员发 /config 即可开启搜索分成。".to_string()
    };
    bot.send_message(
        chat.id,
        format!(
            "👋 {}已加入本群！\n群成员发送「{prefixes} 关键词」即可搜索，结果 {} 秒后自动清理，不刷屏。\n{owner_line}",
            ctx.brand.name,
            gs.auto_delete_secs
        ),
    )
    .disable_notification(true)
    .await?;
    Ok(())
}

/// Inline feedback (enable with BotFather /setinlinefeedback): the result a user
/// actually picked is a click signal for ranking.
async fn handle_chosen_inline_result(
    r: ChosenInlineResult,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    if let Some(doc_id) = r.result_id.strip_prefix("d:") {
        if let Ok(Some(doc)) = ctx.engine.storage.get_document(doc_id).await {
            let _ = ctx
                .engine
                .storage
                .record_click(&doc.doc_id, Some(r.from.id.0 as i64), doc.doc_kind)
                .await;
        }
    }
    Ok(())
}

/// Sets per-scope command menus (shared by system bots and user-cloned bots).
async fn configure_bot_commands(bot: &TgBot, brand: &crate::brand::Brand) {
    use crate::commands::{published_for, CommandScope};
    let private = published_for(CommandScope::Private, &brand.name);
    let group_members = published_for(CommandScope::GroupMember, &brand.name);
    let group_admins = published_for(CommandScope::GroupAdmin, &brand.name);
    let _ = bot.set_my_commands(private).scope(BotCommandScope::AllPrivateChats).await;
    let _ = bot.set_my_commands(group_members).scope(BotCommandScope::AllGroupChats).await;
    let _ = bot.set_my_commands(group_admins).scope(BotCommandScope::AllChatAdministrators).await;
}

/// Sets per-scope command menus and applies the shared Bot profile (system-managed bots only).
async fn configure_bot_profile(
    bot: &TgBot,
    brand: &crate::brand::Brand,
    profile: &crate::profile::ResolvedBotProfile,
    token: &str,
) {
    configure_bot_commands(bot, brand).await;
    if let Err(e) = crate::profile::push_to_token(token, profile).await {
        tracing::warn!(error = %e, "push bot profile failed");
    }
}


async fn handle_inline_query(
    bot: TgBot,
    q: InlineQuery,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        let _ = bot
            .answer_inline_query(q.id, Vec::<InlineQueryResult>::new())
            .await;
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let query_str = q.query.trim();
    if query_str.is_empty() {
        // No query yet: offer a shortcut into the bot instead of an empty list.
        bot.answer_inline_query(q.id, Vec::<InlineQueryResult>::new())
            .button(InlineQueryResultsButton {
                text: format!("🔍 输入关键词搜索，或点此打开{}", ctx.brand.name),
                kind: InlineQueryResultsButtonKind::StartParameter("inline".into()),
            })
            .cache_time(300)
            .await?;
        return Ok(());
    }

    // `offset` is the page Telegram asks for when the user scrolls (next_offset below).
    let page: usize = q.offset.parse().unwrap_or(1).max(1);
    let req = SearchRequest {
        raw_query: query_str.to_string(),
        page,
        page_size: 20,
        tg_user_id: Some(q.from.id.0 as i64),
        bot_profile: ctx.endpoint.profile_mode,
        record_search_log: false,
        ..Default::default()
    };

    let Ok(resp) = ctx.engine.search(req).await else {
        return Ok(());
    };
    let token = query_token(query_str);
    let _ = ctx.engine.storage.put_query_token(&token, query_str).await;

    let articles: Vec<InlineQueryResult> = resp
        .hits
        .iter()
        .map(|hit| {
            let d = &hit.document;
            let title = clean_title(&d.title, &d.peer_title, 60);
            let mut desc = vec![d.peer_title.clone()];
            if let Some(dur) = d.media_meta.human_duration() {
                desc.push(dur);
            }
            if hit.impersonation_warning {
                desc.push("⚠️ 疑似高仿".into());
            }
            let desc = desc.join(" · ");
            let msg_html = format!(
                "{} <a href=\"{}\">{}</a>\n<i>{}</i>",
                d.doc_kind.icon(),
                escape_html(&d.url),
                escape_html(&title),
                escape_html(&desc)
            );
            // Stable ids (`d:<doc_id>`, max 64 bytes) let chosen_inline_result feedback
            // credit the right document and let Telegram cache results correctly.
            let id = if d.doc_id.len() <= 62 { format!("d:{}", d.doc_id) } else { format!("h:{}", query_token(&d.doc_id)) };
            let item = InlineQueryResultArticle::new(
                id,
                format!("{} {}", d.doc_kind.icon(), title),
                InputMessageContent::Text(
                    InputMessageContentText::new(msg_html).parse_mode(ParseMode::Html),
                ),
            )
            .description(desc);
            InlineQueryResult::Article(item)
        })
        .collect();

    let mut answer = bot
        .answer_inline_query(q.id, articles)
        // Results use the searcher's category affinity, so they are personal.
        .is_personal(true)
        .cache_time(60)
        .button(InlineQueryResultsButton {
            text: format!("在机器人里看「{}」的全部结果", truncate_chars(query_str, 12)),
            kind: InlineQueryResultsButtonKind::StartParameter(format!("q_{token}")),
        });
    if resp.has_next_page {
        answer = answer.next_offset((page + 1).to_string());
    }
    answer.await?;
    Ok(())
}

pub(crate) fn truncate_chars(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out
}

async fn send_recharge_order(
    bot: &TgBot,
    payment: &sousou_payments::PaymentService,
    chat_id: ChatId,
    user_id: i64,
    cents: i64,
    edit_message: Option<MessageId>,
) -> std::result::Result<(), teloxide::RequestError> {
    match payment.create_order(user_id, cents).await {
        Ok(order) => {
            let url = order.payment_url.clone().unwrap_or_default();
            let mut rows = Vec::new();
            if let Ok(parsed) = Url::parse(&url) {
                rows.push(vec![InlineKeyboardButton::url("💳 打开收银台", parsed)]);
            }
            let expires = order
                .expires_at
                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_else(|| "以收银台显示为准".to_string());
            let text = format!(
                "🧾 <b>支付订单已创建</b>\n订单号：<code>{}</code>\n金额：<code>${:.2}</code>\n到期：{}\n\n支付成功后会自动记入推广金余额，可在「我的」菜单查看。",
                order.order_id,
                order.amount_cents as f64 / 100.0,
                expires
            );
            let markup = (!rows.is_empty()).then(|| InlineKeyboardMarkup::new(rows));
            if let Some(message_id) = edit_message {
                let mut edit = bot
                    .edit_message_text(chat_id, message_id, text.clone())
                    .parse_mode(ParseMode::Html);
                if let Some(kb) = markup.clone() {
                    edit = edit.reply_markup(kb);
                }
                if edit.await.is_ok() {
                    return Ok(());
                }
            }
            let mut request = bot
                .send_message(chat_id, text)
                .parse_mode(ParseMode::Html);
            if let Some(kb) = markup {
                request = request.reply_markup(kb);
            }
            request.await?;
        }
        Err(e) => {
            bot.send_message(chat_id, format!("⚠️ 创建支付订单失败：{e}"))
                .await?;
        }
    }
    Ok(())
}

/// Parses a user-supplied recharge amount into USDT cents.
/// Accepts 12.5, $12.5, 20 USDT, 20usdt and 1,000.5; rejects zero/negative/NaN.
fn parse_recharge_amount(raw: &str) -> Option<i64> {
    let token = raw.split_whitespace().next()?.trim();
    let cleaned = token
        .trim_start_matches('$')
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .replace(',', "");
    let amount: f64 = cleaned.parse().ok()?;
    if !amount.is_finite() || amount <= 0.0 {
        return None;
    }
    let cents = (amount * 100.0).round() as i64;
    (cents > 0).then_some(cents)
}

/// Infers the payout chain from a receiving address: TRON base58 (`T` + 33 chars) or
/// TON (raw `0:<64 hex>` / user-friendly 48-char base64url).
fn withdrawal_chain_for_address(addr: &str) -> Option<&'static str> {
    const B58: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    if addr.len() == 34 && addr.starts_with('T') && addr.chars().all(|c| B58.contains(c)) {
        return Some("TRC20");
    }
    if let Some(hex) = addr.strip_prefix("0:").or_else(|| addr.strip_prefix("-1:")) {
        if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some("TON");
        }
    }
    if addr.len() == 48
        && addr
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '+' || c == '/')
    {
        return Some("TON");
    }
    None
}

pub(crate) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewButton {
    pub text: String,
    /// url | webapp | callback | inline | other
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback: Option<String>,
    /// 来源菜单节点 id：有值表示该按钮是 menu_items 树里的可编排按钮；None 为动态/系统按钮。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<i64>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewVar {
    pub key: String,
    pub label: String,
    pub description: String,
    /// `config` = 品牌配置变量；`dynamic` = 页面实时数据变量。
    pub kind: &'static str,
    pub value: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewPage {
    pub text: String,
    pub rows: Vec<Vec<MenuPreviewButton>>,
    /// 当前生效的正文模板（节点覆盖优先，否则为默认模板）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template: Option<String>,
    /// 内置默认正文模板。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template_default: Option<String>,
    /// 模板 key（submenu / hot_keywords / 各 builtin page key …）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template_key: Option<String>,
    /// 当前页面可用变量（配置 + 动态）及其实时渲染值。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_vars: Vec<MenuPreviewVar>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuRootPreview {
    pub text: String,
    /// 兼容字段：根菜单不再拼接固定入口行，恒为空。
    pub fixed_rows: Vec<Vec<MenuPreviewButton>>,
    /// 与 Telegram 完全一致的根菜单键盘（由 start_page 真实渲染）。
    pub rows: Vec<Vec<MenuPreviewButton>>,
    /// 聊天底部常驻菜单按钮文案（仅在配置了 https public_base_url 时存在）。
    pub menu_button: Option<String>,
    /// /start 第二条消息（输入框提示语）的真实文案。
    pub hint_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template_default: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_vars: Vec<MenuPreviewVar>,
}

fn preview_var_list(
    template_key: &str,
    brand: &crate::brand::Brand,
    values: &std::collections::BTreeMap<&'static str, String>,
) -> Vec<MenuPreviewVar> {
    let mut out = Vec::new();
    for spec in crate::body_vars::CONFIG_VARS {
        out.push(MenuPreviewVar {
            key: spec.key.to_string(),
            label: spec.label.to_string(),
            description: spec.description.to_string(),
            kind: "config",
            value: crate::body_vars::resolve_var(spec.key, brand, values).unwrap_or_default(),
        });
    }
    for spec in crate::body_vars::dynamic_vars_for(template_key) {
        out.push(MenuPreviewVar {
            key: spec.key.to_string(),
            label: spec.label.to_string(),
            description: spec.description.to_string(),
            kind: "dynamic",
            value: values.get(spec.key).cloned().unwrap_or_default(),
        });
    }
    out
}

fn preview_page_view(page: &PageView, brand: &crate::brand::Brand) -> MenuPreviewPage {
    let mut out = MenuPreviewPage {
        text: page.text().to_string(),
        rows: preview_rows(page.rows.clone()),
        body_template: None,
        body_template_default: None,
        body_template_key: None,
        body_vars: Vec::new(),
    };
    if let Some(meta) = &page.body_template {
        out.body_template = Some(meta.template.clone());
        out.body_template_default = Some(meta.default_template.clone());
        out.body_template_key = Some(meta.key.to_string());
        out.body_vars = preview_var_list(meta.key, brand, &meta.vars);
    }
    out
}

fn preview_button(b: &crate::page_view::ButtonSpec) -> MenuPreviewButton {
    use crate::page_view::ButtonKind as K;
    let (kind, url, callback) = match b.kind {
        K::Url => ("url".to_string(), Some(b.target.clone()), None),
        K::WebApp => ("webapp".to_string(), Some(b.target.clone()), None),
        K::Callback => ("callback".to_string(), None, Some(b.target.clone())),
        K::SwitchInline => ("inline".to_string(), None, None),
    };
    MenuPreviewButton { text: b.text.clone(), kind, url, callback, node_id: b.node_id }
}

fn preview_rows(rows: Vec<Vec<crate::page_view::ButtonSpec>>) -> Vec<Vec<MenuPreviewButton>> {
    rows.iter()
        .map(|row| row.iter().map(preview_button).collect())
        .collect()
}

/// 提现输入处理：`金额 地址`（如 `10 T...` 或 `10 UQ...`），仅私聊 PendingInput 触发。
async fn withdraw_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    user_id: i64,
    input: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let min_usdt = ctx.withdraw_min_cents as f64 / 100.0;
    let usage = format!(
        "🏦 <b>收益提现</b>\n请发送：<code>金额 收款地址</code>（例如 <code>10 T...</code>）\n• 支持 USDT-TRC20 与 TON\n• 单笔最低 <code>${:.2}</code>\n• 提交后冻结对应收益，管理员审核通过后打款\n• 发 /cancel 取消",
        min_usdt
    );
    let mut parts = input.split_whitespace();
    let (Some(amount_str), Some(address)) = (parts.next(), parts.next()) else {
        bot.send_message(msg.chat.id, usage).parse_mode(ParseMode::Html).await?;
        return Ok(());
    };
    let amount_cents = amount_str
        .trim_start_matches('$')
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| (v * 100.0).round() as i64);
    let Some(amount_cents) = amount_cents else {
        bot.send_message(msg.chat.id, usage).parse_mode(ParseMode::Html).await?;
        return Ok(());
    };
    if amount_cents < ctx.withdraw_min_cents {
        bot.send_message(
            msg.chat.id,
            format!("⚠️ 单笔最低提现 <code>${:.2}</code>。", min_usdt),
        )
        .parse_mode(ParseMode::Html)
        .await?;
        return Ok(());
    }
    let Some(chain) = withdrawal_chain_for_address(address) else {
        bot.send_message(
            msg.chat.id,
            "⚠️ 收款地址格式无法识别：请填写 USDT-TRC20（T 开头 34 位）或 TON 地址。",
        )
        .await?;
        return Ok(());
    };
    let reply = match ctx
        .engine
        .storage
        .create_withdrawal(user_id, amount_cents, chain, address)
        .await
    {
        Ok(req) => format!(
            "✅ 提现申请 <code>#{}</code> 已提交：<code>${:.2}</code> → {} <code>{}</code>\n已冻结对应收益，审核打款后会在后台标记完成。",
            req.id,
            req.amount_cents as f64 / 100.0,
            req.chain,
            html_escape(&req.address),
        ),
        Err(SousouError::InsufficientBalance { available, .. }) => format!(
            "⚠️ 可提现收益不足，当前可提 <code>${:.2}</code>。",
            available as f64 / 100.0
        ),
        Err(e) => {
            tracing::warn!("withdrawal request failed: {e}");
            "⚠️ 提现申请提交失败，请稍后重试。".to_string()
        }
    };
    bot.send_message(msg.chat.id, reply).parse_mode(ParseMode::Html).await?;
    Ok(())
}

async fn report_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
    body: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let (target, reason) = match body.split_once(char::is_whitespace) {
        Some((t, r)) => (t.trim(), r.trim()),
        None => (body, ""),
    };
    let reply = match ctx.engine.storage.create_report(Some(uid), target, reason).await {
        Ok(id) => format!("✅ 感谢反馈，举报 <code>#{id}</code> 已进入风控审核队列。"),
        Err(e) => {
            tracing::warn!("failed to store report: {e}");
            "⚠️ 举报暂时提交失败，请稍后重试。".to_string()
        }
    };
    bot.send_message(msg.chat.id, reply).parse_mode(ParseMode::Html).await?;
    Ok(())
}
async fn submit_target_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
    target_str: &str,
) -> std::result::Result<(), teloxide::RequestError> {        if target_str.is_empty() {
            bot.send_message(
                msg.chat.id,
                "📥 用法：<code>/submit @channel_username</code> 或 <code>/submit https://t.me/+InviteHash</code>",
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        }
        if SafetySentinel::check_text(target_str).is_err() {
            bot.send_message(msg.chat.id, "⛔ 触发安全红线规则，拒绝收录。")
                .await?;
            return Ok(());
        }

        // 前置条件：机器人必须已在目标群/频道，且提交人必须是群主或管理员。
        // 私聊提交只接受公开 @username；群内提交优先使用当前群。
        let parsed = SnowballTarget::parse_single(target_str);
        let current_chat = target_str.is_empty()
            && (msg.chat.is_group() || msg.chat.is_supergroup() || msg.chat.is_channel());
        let target_info = if current_chat {
            None
        } else {
            match parsed.as_ref() {
                Some(SnowballTarget::PublicUsername(u)) => {
                    bot.get_chat(format!("@{u}")).await.ok()
                }
                _ => None,
            }
        };
        let (chat_id, chat_title, chat_username, is_channel) = if current_chat {
            (
                msg.chat.id,
                msg.chat.title().unwrap_or("未命名群组").to_string(),
                msg.chat.username().map(str::to_string),
                msg.chat.is_channel(),
            )
        } else if let Some(info) = target_info {
            (
                info.id,
                info.title().unwrap_or("未命名频道").to_string(),
                info.username().map(str::to_string),
                info.is_channel(),
            )
        } else {
            bot.send_message(
                msg.chat.id,
                "⚠️ 无法从私聊核验目标。请先在目标群/频道内把机器人设为管理员，再在群内发送 <code>/submit</code>；或使用公开的 <code>@username</code>。",
            )
            .parse_mode(ParseMode::Html)
            .await?;
            return Ok(());
        };

        let bot_id = bot.get_me().await.map(|m| m.id.0 as i64).unwrap_or(0);
        let bot_admin = bot_id != 0 && is_chat_admin(&bot, chat_id, bot_id).await;
        let requester_admin = is_chat_admin(&bot, chat_id, uid).await;
        if !bot_admin || !requester_admin {
            bot.send_message(
                msg.chat.id,
                "⛔ 收录前置条件未满足：请先把机器人拉进群组/频道并设为管理员，再由群主或管理员提交。",
            )
            .await?;
            return Ok(());
        }

        let Some(username) = chat_username
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        else {
            bot.send_message(
                msg.chat.id,
                "⚠️ 该群组/频道没有公开用户名，暂不能加入日常采集队列。请先设置公开链接后再提交。",
            )
            .await?;
            return Ok(());
        };

        let members = bot
            .get_chat_member_count(chat_id)
            .await
            .map(|n| n as i32)
            .unwrap_or(0);
        if let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(chat_id.0).await {
            if !gs.bot_is_admin {
                gs.bot_is_admin = true;
                let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
            }
        }

        let existing = ctx
            .engine
            .storage
            .get_submission_review_by_chat(chat_id.0)
            .await
            .ok()
            .flatten();
        if let Some(existing) = existing {
            if existing.status == "approved" {
                bot.send_message(msg.chat.id, "ℹ️ 该群组/频道已经收录，无需重复提交。").await?;
                return Ok(());
            }
            if existing.status == "pending" || existing.status == "observing" {
                bot.send_message(
                    msg.chat.id,
                    "⏳ 该群组/频道已进入 3 天观察期，达标后会自动收录；期间请保持机器人为管理员。",
                )
                .await?;
                return Ok(());
            }
        }

        let review = match ctx
            .engine
            .storage
            .upsert_submission_review(&SubmissionReview {
                id: 0,
                chat_id: chat_id.0,
                chat_username: Some(username.to_string()),
                chat_title: chat_title.clone(),
                kind: if is_channel { "channel" } else { "group" }.to_string(),
                submitted_by: uid,
                member_count: members,
                bot_admin: true,
                status: "observing".to_string(),
                review_note: String::new(),
                corrected_kind: None,
                corrected_score: None,
                algorithm_score: 0.0,
                reviewed_by: None,
                reviewed_at: None,
                created_at: None,
                updated_at: None,
                source_bot_username: ctx.endpoint.username.clone(),
                snapshot: serde_json::json!({
                    "channel": ctx.endpoint.username.clone(),
                    "source": uid,
                    "kind": if is_channel { "channel" } else { "group" },
                    "chat_title": chat_title,
                    "chat_username": username,
                    "member_count": members,
                    "captured_at": chrono::Utc::now(),
                }),
            })
            .await
        {
            Ok(r) => r,
            Err(e) => {
                bot.send_message(msg.chat.id, format!("⚠️ 写入审核队列失败：{e}")).await?;
                return Ok(());
            }
        };

        let _ = ctx
            .engine
            .storage
            .upsert_submission_observation(&sousou_core::SubmissionObservation {
                submission_id: review.id,
                started_at: chrono::Utc::now(),
                last_checked_at: None,
                sample_posts: 0,
                metric_score: 0.0,
                decision_source: String::new(),
                decided_at: None,
            })
            .await;

        let queue_target = SnowballTarget::PublicUsername(username.to_ascii_lowercase());
        let queued = ctx
            .engine
            .storage
            .enqueue_crawl_task(queue_target.to_crawl_task("owner_submit", 90, Some(uid)))
            .await
            .unwrap_or(false);
        let reply = format!(
            "✅ 已提交收录申请 <code>@{}</code>\n📥 已自动加入日常采集队列：{}\n🧾 审核编号：<code>#{}</code>\n审核通过后会按算法权重进入对应榜单。",
            escape_html(username),
            if queued { "已入队" } else { "已在队列/索引中" },
            review.id
        );
        bot.send_message(msg.chat.id, reply)
            .parse_mode(ParseMode::Html)
            .await?;
        return Ok(());
}

fn preview_bot_context(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    brand: crate::brand::Brand,
) -> BotRuntimeContext {
    BotRuntimeContext {
        endpoint: BotEndpointConfig {
            token: "preview".to_string(),
            username: username.to_string(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
        },
        engine,
        group_prefixes: vec![],
        public_base_url,
        withdraw_min_cents: 0,
        payment,
        inputs: Arc::new(PendingInputs::new()),
        group_card_seen: Arc::new(dashmap::DashMap::new()),
        bot_id: 0,
        brand,
        owner_tg_uid: None,
    }
}

/// Admin preview: 真实渲染 Bot /start 页（实际欢迎语 + 与 Telegram 同源的完整根键盘）。
pub async fn preview_menu_root(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    _uid: i64,
    _display_name: &str,
) -> MenuRootPreview {
    let brand = crate::brand::load(&engine).await;
    // 预览始终展示品牌组件定义的 BotMenuButton 文案（真实 Bot 需 HTTPS 公网地址才下发）。
    let menu_button = Some(brand.menu_button_text());
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand);
    let page = start_page(&ctx).await;
    let text = page.body.clone();
    let rows = preview_rows(page.rows);
    let (default_tpl, effective_tpl) = crate::menu::root_welcome_templates(&ctx).await;
    let hint_text = crate::menu::start_hint_text(&ctx).await;
    let empty = std::collections::BTreeMap::new();
    let body_vars = preview_var_list("root", &ctx.brand, &empty);
    MenuRootPreview {
        text,
        fixed_rows: Vec::new(),
        rows,
        menu_button,
        hint_text,
        body_template: Some(effective_tpl),
        body_template_default: Some(default_tpl),
        body_template_key: Some("root".to_string()),
        body_vars,
    }
}

/// 能力页面的真实预览分发（只做渲染，不执行副作用）。
pub async fn capability_preview_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    capability: &str,
    args: &str,
) -> Option<PageView> {
    if let Some(page) = crate::capabilities::planned_page(capability) {
        return Some(page);
    }
    let arg = args.trim();
    let page = match capability {
        "nav.start" => crate::menu::start_page(ctx).await,
        "hot.window" => crate::pages::render_hot_page(ctx, HotWindow::from_code(arg).unwrap_or(HotWindow::DEFAULT)).await,
        "discover.categories" => crate::pages::render_discover_categories(ctx).await,
        "ranking.overview" => crate::pages::render_rank_overview(ctx).await,
        "ranking.board" => {
            crate::pages::render_rank_board(ctx, if arg.is_empty() { "newcomer" } else { arg }).await
        }
        "me.overview" => crate::pages::render_me_overview(ctx, uid, display_name).await,
        "me.marketing" => crate::pages::render_me_marketing(ctx, uid).await,
        "me.billing" => crate::pages::render_me_bills(ctx, uid).await,
        "me.recharge" => match arg {
            "usdt" => crate::pages::render_me_usdt(ctx),
            _ => crate::pages::render_me_recharge("a:nav.start"),
        },
        "me.invite" => crate::pages::render_me_invite(ctx, uid, "a:nav.start").await,
        "me.growth" => crate::pages::render_me_growth(ctx, uid).await,
        "me.report" => crate::pages::render_me_report(ctx, uid).await,
        "me.recall" => crate::pages::render_me_recall(ctx, uid).await,
        "me.assets" => {
            crate::pages::render_me_assets(ctx, uid, if arg == "channel" { "channel" } else { "group" }).await
        }
        "bot.clone" => crate::pages::render_me_clone_bot(ctx),
        "help.home" => crate::pages::render_help_home(ctx).await,
        "help.search" => crate::pages::render_help_search(ctx).await,
        "help.index" => crate::pages::render_help_index(ctx),
        "help.admin" => crate::pages::render_help_admin(),
        "help.growth" => crate::pages::render_help_growth(ctx),
        "help.commands" => crate::pages::render_help_commands(ctx),
        "help.announce" => crate::pages::render_help_announce(ctx),
        "earn.home" => crate::pages::render_earn_home(ctx, uid).await,
        "earn.invite" => crate::pages::render_earn_share(ctx, uid, "a:nav.start"),
        "earn.badge" => crate::pages::render_earn_badge(ctx),
        "earn.bio" => crate::pages::render_earn_bio(ctx),
        "wallet.withdraw" => crate::pages::render_wallet_withdraw(ctx, uid).await,
        _ => {
            let meta = crate::capabilities::find(capability)?;
            let status = if crate::capabilities::planned_page(capability).is_some() { "Planned" } else { "Ready" };
            let text = format!(
                "⚙️ <b>{}</b>\n\n能力 ID：<code>{}</code>\n状态：{} · 分组：{}\n\n该能力为动作型，点击后直接执行对应操作，无独立页面。",
                html_escape(meta.title),
                html_escape(meta.id),
                status,
                html_escape(meta.group),
            );
            return Some(
                PageView::new("", text)
                    .with_capability(meta.id)
                    .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
            );
        }
    };
    Some(page)
}

/// Admin preview: 直接按能力 id + 参数渲染真实页面（用于编排页模拟点击）。
pub async fn preview_capability(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    capability: &str,
    args: &str,
) -> Option<MenuPreviewPage> {
    let brand = crate::brand::load(&engine).await;
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand);
    let page = capability_preview_page(&ctx, uid, display_name, capability, args).await?;
    Some(preview_page_view(&page, &ctx.brand))
}

/// Admin preview: 按 Bot 真实渲染路径生成指定菜单节点的文本与完整键盘（含内置页默认按钮 / 能力页）。
pub async fn preview_menu_node(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    node_id: i64,
) -> Option<MenuPreviewPage> {
    let brand = crate::brand::load(&engine).await;
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand);
    let page = match render_menu_node(&ctx, uid, display_name, node_id).await {
        Some(page) => page,
        None => {
            // 叶子 capability 节点（如 a:hot.window / a:ranking.board）没有菜单页，按能力真实预览。
            let all = ctx.engine.storage.list_menu_items().await.ok()?;
            let node = all.iter().find(|m| m.id == node_id)?;
            if node.kind != "capability" {
                return None;
            }
            let capability = node.payload.get("capability").and_then(|v| v.as_str()).unwrap_or("");
            let args = node.payload.get("args").and_then(|v| v.as_str()).unwrap_or("");
            capability_preview_page(&ctx, uid, display_name, capability, args).await?
        }
    };
    Some(preview_page_view(&page, &ctx.brand))
}
/// 编排页模拟器：用与线上 Bot 相同的 PageView 渲染器/搜索引擎处理一条命令或关键词消息。
/// 只读、无副作用（不发送 Telegram 请求、不记搜索日志）；供后台手机模拟「发送消息」。
pub async fn simulate_bot_message(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    text: &str,
) -> Option<MenuPreviewPage> {
    let input = text.trim();
    if input.is_empty() {
        return None;
    }
    let brand = crate::brand::load(&engine).await;
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand);
    // ReplyKeyboardMarkup 按钮文案：与线上 Bot 一样按普通消息文本路由。
    if let Some(capability) = reply_keyboard_action(input) {
        let page = match capability {
            "nav.start" => start_page(&ctx).await,
            "discover.categories" => render_discover_categories(&ctx).await,
            "me.overview" => match try_render_tree_page(&ctx, uid, display_name, "me_overview").await {
                Some(page) => page,
                None => render_me_overview(&ctx, uid, display_name).await,
            },
            _ => start_page(&ctx).await,
        };
        return Some(preview_page_view(&page, &ctx.brand));
    }
    if input.starts_with('/') {
        let name = command_head(input).trim_start_matches('/').to_ascii_lowercase();
        let home = || {
            PageView::new("", "该命令暂时没有可预览页面。")
                .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]])
        };
        let page = match name.as_str() {
            "start" => start_page(&ctx).await,
            "help" => match try_render_tree_page(&ctx, uid, display_name, "help").await {
                Some(page) => page,
                None => render_help_home(&ctx).await,
            },
            "cancel" => PageView::new("", "当前没有可取消的操作。")
                .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
            _ => match crate::commands::find(&name) {
                Some(spec) => {
                    if let Some(page) = crate::capabilities::planned_page(spec.capability) {
                        page
                    } else if let Some(page) =
                        capability_preview_page(&ctx, uid, display_name, spec.capability, "").await
                    {
                        page
                    } else {
                        home()
                    }
                }
                None => PageView::new(
                    "",
                    "未识别的命令，发送 /start 查看菜单或直接发送关键词搜索。",
                )
                .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
            },
        };
        return Some(preview_page_view(&page, &ctx.brand));
    }

    // 关键词搜索：与 Bot 私聊搜索同一 SearchEngine + render_search_page。
    let req = SearchRequest {
        raw_query: input.to_string(),
        category_filter: None,
        video_filter: VideoSubFilter::All,
        facets: Default::default(),
        branch_filter: None,
        minor_filter: false,
        sort_mode: SortMode::Relevance,
        page: 1,
        page_size: 8,
        tg_user_id: if uid > 0 { Some(uid) } else { None },
        source_group_id: None,
        bot_profile: BotProfileMode::FullAccess,
        explain: false,
        record_search_log: false,
    };
    let page = match ctx.engine.search(req.clone()).await {
        Ok(resp) => {
            let qid = query_token(input);
            let _ = ctx.engine.storage.put_query_token(&qid, input).await;
            render_search_page(&resp, &req, &qid, None, PageContext::Private)
        }
        Err(SousouError::SafetyBlocked(_)) => PageView::new("", "⛔ 查询包含平台违禁红线词汇，已拦截。")
            .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
        Err(e) => PageView::new("", format!("搜索暂时不可用：{}", html_escape(&e.to_string())))
            .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
    };
    Some(preview_page_view(&page, &ctx.brand))
}

#[cfg(test)]
mod withdraw_tests {
    use super::withdrawal_chain_for_address;

    #[test]
    fn detects_payout_chains() {
        assert_eq!(withdrawal_chain_for_address("TXYZopYRdj2D9XRtbG411XZZ3kM5VkAeBf"), Some("TRC20"));
        assert_eq!(withdrawal_chain_for_address("EQD4FPq-PRDieyQKkizFTRtSDyucUIqrj0v_zXJmqaDp6_0t"), Some("TON"));
        assert_eq!(
            withdrawal_chain_for_address("0:83dfd552e63729b472fcbcc8c45ebcc6691702558b68ec7527e1ba403a0f31a8"),
            Some("TON")
        );
        assert_eq!(withdrawal_chain_for_address("0xabc"), None);
        assert_eq!(withdrawal_chain_for_address("TOOSHORT"), None);
    }
}

#[cfg(test)]
mod recharge_tests {
    use super::parse_recharge_amount;

    #[test]
    fn parses_custom_recharge_amounts() {
        assert_eq!(parse_recharge_amount("12.5"), Some(1250));
        assert_eq!(parse_recharge_amount("$20"), Some(2000));
        assert_eq!(parse_recharge_amount("20 USDT"), Some(2000));
        assert_eq!(parse_recharge_amount("20usdt"), Some(2000));
        assert_eq!(parse_recharge_amount("1,000.5"), Some(100050));
        assert_eq!(parse_recharge_amount("0"), None);
        assert_eq!(parse_recharge_amount("-5"), None);
        assert_eq!(parse_recharge_amount("abc"), None);
    }
}

#[cfg(test)]
mod hot_page_tests {
    use super::*;
    use sousou_index::SearchEngine;
    use sousou_storage::MemoryStorage;
    use std::sync::Arc;

    async fn test_ctx() -> BotRuntimeContext {
        let storage = Arc::new(MemoryStorage::new());
        let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
        for _ in 0..3 {
            storage
                .record_search_log(None, None, "test_bot", "星际穿越", "all", 1, 10, "private")
                .await
                .unwrap();
        }
        BotRuntimeContext {
            endpoint: BotEndpointConfig {
                token: "t".into(),
                username: "test_bot".into(),
                profile_mode: BotProfileMode::FullAccess,
                companion_bot_username: None,
            },
            engine,
            group_prefixes: vec![],
            public_base_url: None,
            withdraw_min_cents: 0,
            payment: None,
            inputs: Arc::new(PendingInputs::new()),
            group_card_seen: Arc::new(dashmap::DashMap::new()),
            bot_id: 0,
            brand: crate::brand::Brand::default(),
            owner_tg_uid: None,
        }
    }

    fn tg(page: PageView) -> (String, InlineKeyboardMarkup) {
        page_parts(page)
    }

    #[tokio::test]
    async fn me_chain_pages_render_with_buttons() {
        let ctx = test_ctx().await;
        // 静态导航键盘已迁入菜单树：渲染器只产出动态按钮行
        let (overview, kb) = tg(render_me_overview(&ctx, 42, "测试用户").await);
        assert!(overview.contains("我的"));
        assert!(kb.inline_keyboard.is_empty(), "overview static keyboard must be tree-driven");

        let (marketing, mkb) = tg(render_me_marketing(&ctx, 42).await);
        assert!(marketing.contains("营销余额"));
        assert!(mkb.inline_keyboard.is_empty(), "marketing static keyboard must be tree-driven");

        let (recharge, kb) = tg(render_me_recharge("a:me.overview"));
        assert!(recharge.contains("请选择存款方式"));
        assert!(kb.inline_keyboard.is_empty(), "recharge static keyboard must be tree-driven");

        let (usdt, kb) = tg(render_me_usdt(&ctx));
        assert!(usdt.contains("未配置在线支付") || usdt.contains("USDT"));
        assert!(kb.inline_keyboard.is_empty(), "no payment configured => no amount buttons");

        let (invite, kb) = tg(render_me_invite(&ctx, 42, "a:me.overview").await);
        assert!(invite.contains("start=a_42"), "{invite}");
        assert_eq!(kb.inline_keyboard.len(), 1, "invite keeps only dynamic share row");
        assert!(kb.inline_keyboard.iter().any(|row| row.iter().any(|b| b.text.contains("电报分享"))));

        let (growth, kb) = tg(render_me_growth(&ctx, 42).await);
        assert!(growth.contains("搜搜增长台"));
        assert!(growth.contains("经营诊断"));
        assert_eq!(kb.inline_keyboard.len(), 1, "growth keeps only dynamic autoself row");

        let (report, kb) = tg(render_me_report(&ctx, 42).await);
        assert!(report.contains("增长报表"));
        assert_eq!(kb.inline_keyboard.len(), 1, "report keeps only weekly toggle row");
        assert!(kb.inline_keyboard.iter().any(|row| row.iter().any(|b| b.text == "🔕 关闭群周报")));

        let (recall, _) = tg(render_me_recall(&ctx, 42).await);
        assert!(recall.contains("召回提醒"));

        let (assets, kb) = tg(render_me_assets(&ctx, 42, "channel").await);
        assert!(assets.contains("频道管理"));
        assert_eq!(kb.inline_keyboard.len(), 1, "assets page renders its own add button");
        assert!(
            kb.inline_keyboard[0].iter().any(|b| b.text.contains("添加新频道")),
            "missing dynamic add-channel button"
        );
    }

    #[tokio::test]
    async fn growth_flags_round_trip_in_settings() {
        let ctx = test_ctx().await;
        assert!(!growth_flag(&ctx, 777, "self_recommend").await);
        assert!(set_growth_flag(&ctx, 777, "self_recommend", true).await);
        assert!(growth_flag(&ctx, 777, "self_recommend").await);
        assert_eq!(
            growth_state(&ctx, 777)
                .await
                .get("self_recommend_interval_days")
                .and_then(|v| v.as_i64()),
            Some(1)
        );
        assert!(set_growth_flag(&ctx, 777, "mutual_push", true).await);
        assert!(growth_flag(&ctx, 777, "mutual_push").await);
        assert!(set_growth_flag(&ctx, 777, "self_recommend", false).await);
        assert!(!growth_flag(&ctx, 777, "self_recommend").await);
    }

    #[tokio::test]
    async fn help_and_earn_pages_render_with_buttons() {
        let ctx = test_ctx().await;
        let (help, kb) = tg(render_help_home(&ctx).await);
        assert!(help.contains("使用帮助"));
        assert!(help.contains("@test_bot"));
        assert!(kb.inline_keyboard.is_empty(), "help static keyboard must be tree-driven");

        let (search, kb) = tg(render_help_search(&ctx).await);
        assert!(search.contains("怎么使用 搜搜 搜索"));
        assert_eq!(kb.inline_keyboard.len(), 1, "help_search keeps dynamic example search row");
        assert!(kb.inline_keyboard[0].iter().any(|b| b.text.contains("搜「电影」")));
        let (index, kb) = tg(render_help_index(&ctx));
        assert!(index.contains("怎么收录群组或频道"));
        assert!(kb.inline_keyboard.is_empty());
        let (cmds, kb) = tg(render_help_commands(&ctx));
        assert!(cmds.contains("/config"));
        assert!(kb.inline_keyboard.is_empty());

        let (earn, ekb) = tg(render_earn_home(&ctx, 42).await);
        assert!(earn.contains("一起赚奖励"));
        assert_eq!(ekb.inline_keyboard.len(), 1, "earn keeps only dynamic share row");

        let (badge, kb) = tg(render_earn_badge(&ctx));
        assert!(badge.contains("昵称新手推广奖励"));
        assert_eq!(kb.inline_keyboard.len(), 1, "badge keeps only claim row");
        let (bio, kb) = tg(render_earn_bio(&ctx));
        assert!(bio.contains("个人简介推广奖励"));
        assert_eq!(kb.inline_keyboard.len(), 1, "bio keeps only claim row");
    }

    #[tokio::test]
    async fn hot_page_has_five_window_buttons_and_defaults_to_three_days() {
        let ctx = test_ctx().await;
        let (text, kb) = page_parts(render_hot_page(&ctx, HotWindow::DEFAULT).await);
        assert!(text.contains("热搜榜 · 近三天"), "{text}");
        assert!(text.contains("星际穿越"), "{text}");
        let row0 = &kb.inline_keyboard[0];
        assert_eq!(row0.len(), 5);
        let labels: Vec<&str> = row0.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["今天", "近三天✓", "近七天", "近一月", "近三月"]);
        assert_eq!(
            row0[1].kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData("a:hot.window:3d".into())
        );
        // keyword deep-link button + back button are present
        assert!(kb
            .inline_keyboard
            .iter()
            .any(|row| row.iter().any(|b| b.text.contains("星际穿越"))));
        assert!(kb
            .inline_keyboard
            .last()
            .unwrap()
            .iter()
            .any(|b| b.text == "🔙 返回菜单"));
    }

    #[tokio::test]
    async fn discover_page_lists_category_buttons_three_per_row() {
        let ctx = test_ctx().await;
        let (text, kb) = tg(render_discover_categories(&ctx).await);
        assert!(text.contains("发现领域"), "{text}");
        assert_eq!(kb.inline_keyboard.len(), 10); // 27 / 3 = 9 rows + back row
        let first: Vec<&str> = kb.inline_keyboard[0]
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(first, vec!["🔍 同城交友", "🔞 成人内容", "🧩 兴趣社区"]);
        assert_eq!(
            kb.inline_keyboard[0][0].kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData("a:discover.categories:0".into())
        );
        assert!(kb
            .inline_keyboard
            .last()
            .unwrap()
            .iter()
            .any(|b| b.text == "🔙 返回"));
    }

    #[tokio::test]
    async fn discover_category_expands_keyword_buttons_then_search() {
        let ctx = test_ctx().await;
        let (text, kb) = tg(render_discover_keywords(&ctx, Some(0)).await);
        assert!(text.contains("同城交友"), "{text}");
        assert!(text.contains("点击关键词即可搜索"), "{text}");
        let first: Vec<&str> = kb.inline_keyboard[0]
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(first, vec!["同城交友", "同城群", "附近交友"]);
        // 关键词按钮是 /start q_<token> 深链，点它才真正搜索。
        match &kb.inline_keyboard[0][0].kind {
            teloxide::types::InlineKeyboardButtonKind::Url(url) => {
                assert!(url.as_str().contains("start=q_"), "{url}");
            }
            other => panic!("expected url button, got {other:?}"),
        }
        let last = kb.inline_keyboard.last().unwrap();
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].text, "🔙 返回");
    }

    #[tokio::test]
    async fn discover_page_has_no_builtin_fallback_when_categories_are_deleted() {
        let ctx = test_ctx().await;
        for c in ctx.engine.storage.list_hot_categories().await.unwrap() {
            ctx.engine.storage.delete_hot_category(&c.slug).await.unwrap();
        }
        let (text, kb) = tg(render_discover_categories(&ctx).await);
        assert!(text.contains("暂无分类"), "{text}");
        assert_eq!(kb.inline_keyboard.len(), 1);
        assert_eq!(kb.inline_keyboard[0][0].text, "🔙 返回");
    }

    #[tokio::test]
    async fn managed_hot_words_are_merged_and_disabled_words_dropped() {
        let ctx = test_ctx().await;
        ctx.engine
            .storage
            .upsert_hot_keyword_meta(&HotKeywordMeta {
                keyword: "运营热词".to_string(),
                category_id: None,
                enabled: true,
                sort: 10,
            })
            .await
            .unwrap();
        ctx.engine
            .storage
            .upsert_hot_keyword_meta(&HotKeywordMeta {
                keyword: "隐藏热词".to_string(),
                category_id: None,
                enabled: false,
                sort: 20,
            })
            .await
            .unwrap();
        let (text, _) = tg(render_hot_page(&ctx, HotWindow::ThreeDays).await);
        assert!(text.contains("运营热词"), "{text}");
        assert!(!text.contains("隐藏热词"), "{text}");
        let first = text.lines().find(|l| l.starts_with("1.")).unwrap_or("");
        assert!(first.contains("运营热词"), "{first}");
    }

    #[tokio::test]
    async fn hot_page_yesterday_window_is_empty_for_fresh_searches() {
        let ctx = test_ctx().await;
        let (text, _) = tg(render_hot_page(&ctx, HotWindow::Yesterday).await);
        assert!(text.contains("热搜榜 · 昨天"), "{text}");
        assert!(!text.contains("星际穿越"), "{text}");
    }

    #[tokio::test]
    async fn rank_overview_lists_four_named_boards() {
        let ctx = test_ctx().await;
        let (text, kb) = page_parts(render_rank_overview(&ctx).await);
        assert!(text.contains("🏆 排行榜"), "{text}");
        for name in ["⭐ 新秀榜", "📣 频道榜", "👥 群组榜", "🎉 内容榜"] {
            assert!(text.contains(name), "missing {name}: {text}");
        }
        assert!(!text.contains("群频道榜"), "{text}");
        assert!(!text.contains("视频榜"), "{text}");
        let callbacks: Vec<String> = kb
            .inline_keyboard
            .iter()
            .flatten()
            .filter_map(|b| match &b.kind {
                teloxide::types::InlineKeyboardButtonKind::CallbackData(d) => Some(d.clone()),
                _ => None,
            })
            .collect();
        for board in ["a:ranking.board:newcomer", "a:ranking.board:channel", "a:ranking.board:group", "a:ranking.board:video"] {
            assert!(callbacks.iter().any(|c| c == board), "missing {board}: {callbacks:?}");
        }
    }

    #[tokio::test]
    async fn default_menu_seed_has_no_soon_placeholders_and_uses_capability_nodes() {
        let ctx = test_ctx().await;
        let items = ctx.engine.storage.list_menu_items().await.unwrap();
        assert!(
            items.iter().all(|m| !m.body_text.contains("即将上线")),
            "menu seeds must not contain 即将上线 placeholders"
        );
        assert!(items.iter().any(|m| {
            m.kind == "capability"
                && m.payload.get("capability").and_then(|v| v.as_str()) == Some("wallet.withdraw")
        }));
        assert!(items.iter().any(|m| {
            m.kind == "capability"
                && m.payload.get("capability").and_then(|v| v.as_str()) == Some("ads.center")
        }));
    }

    #[tokio::test]
    async fn default_root_menu_matches_soso_eight_entries() {
        let ctx = test_ctx().await;
        let page = start_page(&ctx).await;
        let labels: Vec<String> = page.rows.iter().flatten().map(|b| b.text.clone()).collect();
        assert_eq!(
            labels,
            vec![
                "🔥 热搜", "🧭 发现", "🏆 群频道榜", "👤 我的",
                "🤝 帮助", "🎁 赚钱", "👥 群组管理", "📣 频道管理",
            ],
            "根菜单必须与 SOSO 采集版一致（4 行 × 2 列，无额外固定按钮）"
        );
        let root = preview_menu_root(
            ctx.engine.clone(),
            ctx.payment.clone(),
            &ctx.endpoint.username,
            None,
            0,
            "超级管理员",
        )
        .await;
        assert!(root.fixed_rows.is_empty());
        assert_eq!(root.rows.iter().map(|r| r.len()).collect::<Vec<_>>(), vec![2, 2, 2, 2]);
        assert_eq!(root.rows[0][0].node_id.is_some(), true, "root preview rows carry node ids");
    }

    #[tokio::test]
    async fn preview_menu_node_supports_capability_nodes() {
        let ctx = test_ctx().await;
        let node = ctx
            .engine
            .storage
            .upsert_menu_item(&MenuItem {
                id: 0,
                parent_id: None,
                slot: 9,
                sort: 10,
                label: "热搜能力".into(),
                icon: "🔥".into(),
                body_text: String::new(),
                kind: "capability".into(),
                payload: serde_json::json!({"capability": "hot.window", "args": "3d"}),
                visibility: "all".into(),
                enabled: true,
            })
            .await
            .unwrap();
        let page = preview_menu_node(
            ctx.engine.clone(),
            ctx.payment.clone(),
            &ctx.endpoint.username,
            None,
            0,
            "超级管理员",
            node.id,
        )
        .await
        .expect("capability node preview");
        assert!(!page.text.is_empty());
        assert!(!page.rows.is_empty());
        let missing = preview_menu_node(
            ctx.engine.clone(),
            ctx.payment.clone(),
            &ctx.endpoint.username,
            None,
            0,
            "超级管理员",
            999_999,
        )
        .await;
        assert!(missing.is_none());
    }

    #[tokio::test]
    async fn simulator_handles_commands_keywords_and_reply_buttons() {
        let ctx = test_ctx().await;
        let root = simulate_bot_message(
            ctx.engine.clone(), ctx.payment.clone(), "test_bot", None, 0, "测试用户", "/start",
        )
        .await
        .expect("/start preview");
        assert!(root.rows.iter().flatten().count() >= 8);
        let help = simulate_bot_message(
            ctx.engine.clone(), ctx.payment.clone(), "test_bot", None, 0, "测试用户", "/help",
        )
        .await
        .expect("/help preview");
        assert!(help.text.contains("帮助"), "{}", help.text);
        let mine = simulate_bot_message(
            ctx.engine.clone(), ctx.payment.clone(), "test_bot", None, 0, "测试用户", "👤 我的",
        )
        .await
        .expect("reply keyboard preview");
        assert!(mine.text.contains("我的"), "{}", mine.text);
        let keyword = simulate_bot_message(
            ctx.engine.clone(), ctx.payment.clone(), "test_bot", None, 0, "测试用户", "星际穿越",
        )
        .await
        .expect("keyword preview");
        assert!(!keyword.text.is_empty());
        assert_eq!(reply_keyboard_action("🏠 首页"), Some("nav.start"));
        assert_eq!(reply_keyboard_action("🧭 发现"), Some("discover.categories"));
        assert_eq!(reply_keyboard_action("随便输入"), None);
    }

    #[tokio::test]
    async fn default_menu_is_data_driven_and_supports_ranking_board_items() {
        let ctx = test_ctx().await;
        let rows = configured_menu_rows(&ctx).await;
        let labels: Vec<String> = rows.iter().flatten().map(|b| b.text.clone()).collect();
        for expected in ["🔥 热搜", "🧭 发现", "🏆 群频道榜", "👤 我的", "🤝 帮助", "🎁 赚钱", "👥 群组管理", "📣 频道管理"] {
            assert!(labels.iter().any(|l| l == expected), "missing {expected}: {labels:?}");
        }
        let board_item = ctx
            .engine
            .storage
            .upsert_menu_item(&MenuItem {
                id: 0,
                parent_id: None,
                slot: 4,
                sort: 10,
                label: "频道榜".into(),
                icon: "📣".into(),
                body_text: String::new(),
                kind: "ranking_board".into(),
                payload: serde_json::json!({"board": "channel"}),
                visibility: "all".into(),
                enabled: true,
            })
            .await
            .unwrap();
        assert!(board_item.id > 0);
        let rows = configured_menu_rows(&ctx).await;
        let expected_suffix = format!(":{}", board_item.id);
        let has_direct = rows.iter().flatten().any(|b| {
            b.text == "📣 频道榜"
                && b.kind == crate::page_view::ButtonKind::Callback
                && b.target.starts_with("m:")
                && b.target.ends_with(&expected_suffix)
        });
        assert!(has_direct, "ranking_board item should route to its menu node");
    }

    fn page_text(page: &PageView) -> &str {
        page.text()
    }

    fn page_labels(page: &PageView) -> Vec<String> {
        page.rows.iter().flatten().map(|b| b.text.clone()).collect()
    }

    fn page_callback(page: &PageView, label: &str) -> Option<String> {
        page.rows
            .iter()
            .flatten()
            .find(|b| b.text == label)
            .map(|b| b.target.clone())
    }

    #[tokio::test]
    async fn menu_tree_renders_nested_submenus_and_builtin_children() {
        let ctx = test_ctx().await;
        let all = ctx.engine.storage.list_menu_items().await.unwrap();
        let me = all
            .iter()
            .find(|m| m.parent_id.is_none() && m.payload.get("page").and_then(|v| v.as_str()) == Some("me_overview"))
            .expect("me root node")
            .clone();
        let page = render_menu_node(&ctx, 42, "测试用户", me.id)
            .await
            .expect("render me tree node");
        assert!(page_text(&page).contains("我的"));
        assert!(
            page_labels(&page).iter().any(|l| l == "📈 营销中心"),
            "missing marketing child: {:?}",
            page_labels(&page)
        );

        let marketing = all
            .iter()
            .find(|m| {
                m.parent_id == Some(me.id)
                    && m.payload.get("page").and_then(|v| v.as_str()) == Some("me_marketing")
            })
            .expect("marketing node")
            .clone();
        let mpage = render_menu_node(&ctx, 42, "测试用户", marketing.id)
            .await
            .expect("render marketing");
        assert!(page_text(&mpage).contains("营销中心"));
        let mlabels = page_labels(&mpage);
        assert!(mlabels.iter().any(|l| l == "🥇 关键词排名广告"), "{mlabels:?}");
        assert!(mlabels.iter().any(|l| l == "🔙 返回"), "{mlabels:?}");

        // 自定义多层节点：正文 + 子按钮 + 返回父节点
        let sub = ctx
            .engine
            .storage
            .upsert_menu_item(&MenuItem {
                id: 0,
                parent_id: Some(me.id),
                slot: 9,
                sort: 10,
                label: "自定义子菜单".into(),
                icon: "🧪".into(),
                body_text: "<b>自定义正文</b>".into(),
                kind: "submenu".into(),
                payload: serde_json::json!({}),
                visibility: "all".into(),
                enabled: true,
            })
            .await
            .unwrap();
        let child = ctx
            .engine
            .storage
            .upsert_menu_item(&MenuItem {
                id: 0,
                parent_id: Some(sub.id),
                slot: 0,
                sort: 10,
                label: "子按钮".into(),
                icon: "👉".into(),
                body_text: String::new(),
                kind: "submenu".into(),
                payload: serde_json::json!({}),
                visibility: "all".into(),
                enabled: true,
            })
            .await
            .unwrap();
        let spage = render_menu_node(&ctx, 42, "测试用户", sub.id).await.unwrap();
        assert!(page_text(&spage).contains("自定义正文"));
        assert!(page_labels(&spage).iter().any(|l| l == "👉 子按钮"));
        let cpage = render_menu_node(&ctx, 42, "测试用户", child.id).await.unwrap();
        let back = page_callback(&cpage, "🔙 返回").expect("child back button");
        assert!(back.starts_with("m:") && back.ends_with(&format!(":{}", sub.id)), "{back}");

        // 旧入口走树节点，展示可编排的「我的」按钮
        let tree_page = try_render_tree_page(&ctx, 42, "测试用户", "me_overview")
            .await
            .expect("tree me overview");
        assert!(page_text(&tree_page).contains("我的"));
        assert!(page_labels(&tree_page).iter().any(|l| l == "📈 营销中心"));

        // 删除父节点时级联删除子节点
        assert!(ctx.engine.storage.delete_menu_item(sub.id).await.unwrap());
        let left = ctx.engine.storage.list_menu_items().await.unwrap();
        assert!(left.iter().all(|m| m.id != sub.id && m.id != child.id));
    }

    #[tokio::test]
    async fn menu_click_modes_route_new_message_url_and_text_override() {
        let ctx = test_ctx().await;
        let all = ctx.engine.storage.list_menu_items().await.unwrap();
        let hash = menu_hash(&all);
        let mut node = MenuItem {
            id: 77,
            parent_id: None,
            slot: 0,
            sort: 10,
            label: "热搜".into(),
            icon: "🔥".into(),
            body_text: String::new(),
            kind: "hot_keywords".into(),
            payload: serde_json::json!({}),
            visibility: "all".into(),
            enabled: true,
        };
        let inline_btn = menu_item_button(&ctx, &node, &hash).unwrap();
        let expected = format!("m:{hash}:77");
        assert_eq!(inline_btn.kind, crate::page_view::ButtonKind::Callback);
        assert_eq!(inline_btn.target, expected);
        node.payload = serde_json::json!({"mode": "new_message"});
        let new_btn = menu_item_button(&ctx, &node, &hash).unwrap();
        assert_eq!(new_btn.kind, crate::page_view::ButtonKind::Callback);
        assert_eq!(new_btn.target, expected);

        let mut link_node = node.clone();
        link_node.id = 78;
        link_node.kind = "url".into();
        link_node.payload = serde_json::json!({"url": "https://example.com/a"});
        let link_btn = menu_item_button(&ctx, &link_node, &hash).unwrap();
        assert_eq!(link_btn.kind, crate::page_view::ButtonKind::Url);

        let me = all
            .iter()
            .find(|m| m.parent_id.is_none() && m.payload.get("page").and_then(|v| v.as_str()) == Some("me_overview"))
            .cloned()
            .unwrap();
        let updated = ctx
            .engine
            .storage
            .upsert_menu_item(&MenuItem {
                body_text: "<b>自定义我的正文</b>".into(),
                ..me
            })
            .await
            .unwrap();
        let page = render_menu_node(&ctx, 42, "测试用户", updated.id).await.unwrap();
        assert!(page_text(&page).contains("自定义我的正文"));
    }
}
#[cfg(test)]
mod rank_render_tests {
    use super::*;
    use serde_json::json;

    fn def(key: &str) -> RankingDef {
        RankingDef {
            key: key.into(),
            title: format!("{key}榜"),
            metric: "manual".into(),
            filter: json!({}),
            limit_n: 20,
            enabled: true,
        }
    }

    #[test]
    fn rank_item_sub_formats_peer_and_video() {
        let peer = json!({"username": "web3_alpha_cn", "member_count": 46800, "grade": "A"});
        assert_eq!(rank_item_sub(&peer, "channel"), "@web3_alpha_cn · 46800 人 · 评级 A");
        let video = json!({"source_peer_title": "蓝光原盘", "views": 68400});
        assert_eq!(rank_item_sub(&video, "video"), "来源 蓝光原盘 · 68400 次观看");
    }

    #[test]
    fn ordered_ranking_defs_follow_contract_order() {
        let defs = vec![def("video"), def("group"), def("channel"), def("newcomer")];
        let ordered = ordered_ranking_defs(&defs);
        let keys: Vec<&str> = ordered.iter().map(|d| d.key.as_str()).collect();
        assert_eq!(keys, vec!["newcomer", "channel", "group", "video"]);
    }

    #[test]
    fn ordered_ranking_defs_drops_legacy_and_unknown_defs() {
        let defs = vec![
            def("video"),
            def("most_active_group"),
            def("group"),
            def("channel"),
            def("newcomer"),
        ];
        let keys: Vec<String> = ordered_ranking_defs(&defs).into_iter().map(|d| d.key).collect();
        assert_eq!(keys, vec!["newcomer", "channel", "group", "video"]);
    }

    #[test]
    fn search_text_units_count_fullwidth_as_two() {
        assert_eq!(search_text_units("abc 123"), 7);
        assert_eq!(search_text_units("中文"), 4);
        assert_eq!(search_text_units("a中"), 3);
    }
}




































#[cfg(test)]
mod search_command_tests {
    use super::{command_args, command_head, parse_group_search_command};

    #[test]
    fn command_args_handles_bot_suffix_and_arguments() {
        assert_eq!(command_head("/help@test_bot"), "/help");
        assert_eq!(command_args("/help", "/help"), Some(""));
        assert_eq!(command_args("/help@test_bot", "/help"), Some(""));
        assert_eq!(command_args("/start q_abc", "/start"), Some("q_abc"));
        assert_eq!(command_args("/helper", "/help"), None);
        assert_eq!(command_args("普通消息", "/help"), None);
    }

    #[test]
    fn parses_group_search_commands_and_ignores_other_slash_commands() {
        assert_eq!(parse_group_search_command("/s 高清"), Some("高清".to_string()));
        assert_eq!(parse_group_search_command("/so 高清 电影"), Some("高清 电影".to_string()));
        assert_eq!(parse_group_search_command("/s@test_bot 高清"), Some("高清".to_string()));
        assert_eq!(parse_group_search_command("/start"), None);
        assert_eq!(parse_group_search_command("/s"), None);
        assert_eq!(parse_group_search_command("普通消息"), None);
    }
}
