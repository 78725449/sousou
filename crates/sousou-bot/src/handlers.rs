use crate::input::{InputKind, PendingInput, PendingInputs, INPUT_TTL};
use crate::menu::*;
use crate::page_view::PageView;
use crate::pages::*;
use crate::render::{build_search_tracked_links, clean_title, escape_html, query_token, render_search_page, PageContext};
use chrono::Utc;
use serde::{Deserialize, Serialize};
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

/// PageView → Telegram 适配器出口（仅测试/无副作用预览使用；实时交付走 `page_parts_tracked`）。
#[cfg(test)]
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
    /// 环境变量配置的主 BOT 用户名（`TELOXIDE_TOKEN` / `BOT_MATRIX_CONFIG`）。
    /// 平台级 BOT 目录由 `platform_bot_directory()` 与本值 + DB 实例实时汇总。
    pub env_bot_usernames: Vec<String>,
    /// 后台编排/测试预览：禁止签发真实 traffic token / 写事件。
    pub preview: bool,
}

impl BotRuntimeContext {
    /// 平台级 BOT 目录（env 主 BOT + DB 系统级 BOT）的唯一运行时读取入口。
    pub async fn platform_bot_directory(&self) -> crate::sub_bot::PlatformBotDirectory {
        let instances = self
            .engine
            .storage
            .list_bot_instances()
            .await
            .unwrap_or_default();
        crate::sub_bot::platform_bot_directory(&self.env_bot_usernames, &instances)
    }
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
    /// 环境变量配置的主 BOT 用户名（克隆回跳与系统 BOT 冲突校验共用）。
    env_bot_usernames: Vec<String>,
    /// D03：角色拆分——ingress 负责收更新/处理消息；notifier 负责出站 job worker。
    enable_ingress: bool,
    enable_jobs: bool,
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
        env_bot_usernames,
        enable_ingress,
        enable_jobs,
    } = spec;
    let uname = endpoint.username.clone();
    if !enable_ingress {
        // 通知/出站节点：不轮询更新、不改资料，只消费共享 bot_jobs 队列。
        if enable_jobs {
            info!("Launching notifier-only Bot @{uname} (shared bot_jobs worker; no update polling)");
            crate::jobs::spawn_worker(bot, engine, uname, shutdown);
        }
        return;
    }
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
        env_bot_usernames,
        preview: false,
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

    // 通用出站任务调度器（延迟删除 / 通知等）：notifier 角色开启时启动。
    if enable_jobs {
        let job_rx = shutdown.clone();
        crate::jobs::spawn_worker(bot.clone(), engine.clone(), uname.clone(), job_rx);
    }

    let handler = dptree::entry()
        .branch(Update::filter_message().endpoint(handle_message))
        .branch(Update::filter_edited_message().endpoint(handle_edited_message))
        .branch(Update::filter_channel_post().endpoint(handle_channel_post))
        .branch(Update::filter_edited_channel_post().endpoint(handle_channel_post))
        .branch(Update::filter_callback_query().endpoint(crate::callbacks::handle_callback))
        .branch(Update::filter_inline_query().endpoint(handle_inline_query))
        .branch(Update::filter_chosen_inline_result().endpoint(handle_chosen_inline_result))
        .branch(Update::filter_my_chat_member().endpoint(handle_my_chat_member))
        .branch(Update::filter_chat_member().endpoint(handle_chat_member))
        .branch(Update::filter_chat_join_request().endpoint(handle_chat_join_request))
        // Bot API 10.5 managed_bot：teloxide 0.17 未识别该类型，以原始 JSON 保留在 Error(Value) 中。
        .branch(
            dptree::filter_map(|update: teloxide::types::Update| match update.kind {
                teloxide::types::UpdateKind::Error(v) if v.get("managed_bot").is_some() => Some(v),
                _ => None,
            })
            .endpoint(handle_managed_bot_update),
        );

    let mut dispatcher = Dispatcher::builder(bot.clone(), handler)
        .dependencies(dptree::deps![ctx])
        .build();

    let token = dispatcher.shutdown_token();
    tokio::spawn(async move {
        let _ = shutdown.changed().await;
        let _ = token.shutdown();
    });

    if owner_tg_uid.is_none() {
        // 系统级 BOT：用原始长轮询监听器显式订阅 managed_bot，其余行为与 teloxide 默认轮询一致。
        let _ = bot.delete_webhook().await;
        let raw_bot = crate::profile::bot_for_token(&endpoint.token);
        let listener = crate::managed_bots::ManagedBotPolling::new(raw_bot);
        let error_handler = teloxide::error_handlers::LoggingErrorHandler::with_custom_text(
            "An error from the update listener",
        );
        dispatcher.dispatch_with_listener(listener, error_handler).await;
    } else {
        dispatcher.dispatch().await;
    }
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

    pub fn spawn_all(&self, shutdown: watch::Receiver<bool>, roles: &sousou_core::NodeRoleSet) {
        let enable_ingress = roles.enabled("ingress");
        let enable_jobs = roles.enabled("notifier");
        if !enable_ingress && !enable_jobs {
            info!("Bot runtime disabled on this node (ingress/notifier roles not enabled)");
            return;
        }
        if self.config.bot_endpoints.is_empty() {
            info!("No TELOXIDE_TOKEN / BOT_MATRIX_CONFIG configured; Telegram main Bots idle (sub-Bots still supervised)");
        }

        let env_usernames: Vec<String> = self
            .config
            .bot_endpoints
            .iter()
            .map(|b| b.username.clone())
            .collect();
        for ep in &self.config.bot_endpoints {
            let bot: TgBot = crate::profile::bot_for_token(&ep.token).throttle(Limits::default());
            let ep = ep.clone();
            let engine = self.engine.clone();
            let group_prefixes = self.config.group_search_prefixes.clone();
            let public_base_url = self.config.public_base_url.clone();
            let withdraw_min_cents = self.config.withdraw_min_cents;
            let payment = self.payment.clone();
            let rx = shutdown.clone();
            let env_usernames = env_usernames.clone();

            tokio::spawn(async move {
                let brand = if enable_ingress {
                    crate::brand::load(&engine).await
                } else {
                    crate::brand::Brand::default()
                };
                let bot_profile = if enable_ingress {
                    crate::profile::load(&engine, &brand).await.resolved(&brand)
                } else {
                    crate::profile::ResolvedBotProfile {
                        name: String::new(),
                        short_description: String::new(),
                        description: String::new(),
                    }
                };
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
                    env_bot_usernames: env_usernames,
                    enable_ingress,
                    enable_jobs,
                })
                .await;
            });
        }

        self.spawn_sub_bot_supervisor(shutdown, enable_ingress, enable_jobs);
    }

    fn spawn_sub_bot_supervisor(
        &self,
        mut shutdown: watch::Receiver<bool>,
        enable_ingress: bool,
        enable_jobs: bool,
    ) {
        let engine = self.engine.clone();
        let payment = self.payment.clone();
        let group_prefixes = self.config.group_search_prefixes.clone();
        let public_base_url = self.config.public_base_url.clone();
        let withdraw_min_cents = self.config.withdraw_min_cents;
        let env_usernames: Vec<String> = self
            .config
            .bot_endpoints
            .iter()
            .map(|b| b.username.clone())
            .collect();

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
                            &env_usernames,
                            enable_ingress,
                            enable_jobs,
                        ).await;
                    }
                    _ = sweep_ticker.tick() => {
                        if enable_ingress {
                            sweep_sub_bot_profiles(&handles, &engine).await;
                        }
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
    env_usernames: &[String],
    enable_ingress: bool,
    enable_jobs: bool,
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
            env_bot_usernames: env_usernames.to_vec(),
            enable_ingress,
            enable_jobs,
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
                    // 主动推送统一走通知层（事件身份幂等；瞬时失败重试）。
                    let fields = drift.join(" / ");
                    crate::jobs::enqueue_notify(
                        engine.storage.as_ref(),
                        &brand.name,
                        owner,
                        "sub_bot_drift",
                        serde_json::json!({
                            "机器人用户名": inst.bot_username,
                            "字段": fields,
                        }),
                        &format!("sub_bot_drift:{}:{owner}", inst.bot_username),
                        None,
                    )
                    .await;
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
        let prompt = crate::sub_bot::clone_prompt_text(&ctx.brand, &ctx.endpoint.username);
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

    let system_usernames = ctx.platform_bot_directory().await.system_usernames;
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
            send_clone_success(&bot, &ctx, msg.chat.id, user_id, &token, &inst).await?;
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

/// 克隆成功回执 + 使用规则推送（手动转发 Token 与 Telegram Managed Bots 快捷创建共用唯一实现）。
async fn send_clone_success(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat_id: teloxide::types::ChatId,
    user_id: i64,
    token: &str,
    inst: &BotInstance,
) -> std::result::Result<(), teloxide::RequestError> {
    let rules = crate::sub_bot::usage_rules(&ctx.brand);
    let child_bot = crate::profile::bot_for_token(token);
    let pushed = child_bot
        .send_message(UserId(user_id as u64), &rules)
        .await
        .is_ok();
    let reply = crate::sub_bot::clone_success_text(&ctx.brand, inst, pushed);
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    if let Ok(url) = format!("https://t.me/{}", inst.bot_username).parse() {
        rows.push(vec![InlineKeyboardButton::url("🤖 打开机器人", url)]);
    }
    bot.send_message(chat_id, reply)
        .parse_mode(ParseMode::Html)
        .disable_link_preview(true)
        .reply_markup(InlineKeyboardMarkup::new(rows))
        .await?;
    if !pushed {
        bot.send_message(chat_id, rules).await?;
    }
    Ok(())
}

/// Telegram Managed Bots：用户通过「点击此处」创建受管 BOT 后，系统 BOT 收到 `managed_bot` 更新。
/// 用 manager 令牌调 `getManagedBotToken` 取 Token 并自动走同一套用户克隆绑定流程。
async fn handle_managed_bot_update(
    bot: TgBot,
    value: serde_json::Value,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    if ctx.owner_tg_uid.is_some() {
        return Ok(());
    }
    let Some(ev) = crate::managed_bots::parse_managed_bot_update(&value) else {
        return Ok(());
    };
    let chat_id = teloxide::types::ChatId(ev.creator_uid);
    let token = match crate::managed_bots::fetch_managed_bot_token(&ctx.endpoint.token, ev.bot_id)
        .await
    {
        Ok(token) => token,
        Err(e) => {
            warn!("managed bot @{} token fetch failed: {e}", ev.bot_username);
            let _ = bot
                .send_message(
                    chat_id,
                    format!(
                        "❌ 机器人 @{} 创建成功，但平台获取 Token 失败：{e}
请改用手动方式：把 @BotFather 的 Token 消息转发给我。",
                        ev.bot_username
                    ),
                )
                .await;
            return Ok(());
        }
    };
    let system_usernames = ctx.platform_bot_directory().await.system_usernames;
    match crate::sub_bot::bind_bot_instance(
        &ctx.engine,
        crate::sub_bot::BindScope::UserClone,
        &token,
        None,
        Some(ev.creator_uid),
        &system_usernames,
    )
    .await
    {
        Ok(inst) => {
            let _ = send_clone_success(&bot, &ctx, chat_id, ev.creator_uid, &token, &inst).await;
        }
        Err(e) => {
            warn!("managed bot @{} bind failed: {e}", ev.bot_username);
            let _ = bot
                .send_message(
                    chat_id,
                    format!("❌ 机器人 @{} 绑定失败：{e}", ev.bot_username),
                )
                .await;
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
    // 用户展示资料缓存（昵称 / @username）：每条消息顺手刷新；身份仍是 tg_user_id。
    if let Some(u) = msg.from.as_ref().filter(|u| !u.is_bot) {
        let nickname = {
            let mut parts: Vec<&str> = Vec::new();
            if !u.first_name.trim().is_empty() {
                parts.push(u.first_name.as_str());
            }
            if let Some(last) = u.last_name.as_deref() {
                if !last.trim().is_empty() {
                    parts.push(last);
                }
            }
            parts.join(" ")
        };
        let _ = ctx
            .engine
            .storage
            .upsert_user_profile(&sousou_core::TgUserProfile {
                tg_user_id: u.id.0 as i64,
                username: u.username.clone().unwrap_or_default(),
                nickname,
            })
            .await;
    }
    let actor = crate::render_frame::actor_from_message(
        &msg,
        &ctx,
        if is_group { EntryKind::OwnSearchGroup } else { EntryKind::BotPrivate },
    );
    // 封禁拦截：Bot 入口统一闸门（与 MiniApp / 后台共用 user_bans）。
    if let Some(uid) = msg.from.as_ref().map(|u| u.id.0 as i64).filter(|u| *u > 0) {
        if let Ok(Some(ban)) = ctx.engine.storage.get_user_ban(uid).await {
            if !is_group {
                let _ = bot
                    .send_message(
                        msg.chat.id,
                        format!("⛔ 你的账号已被限制：{}", if ban.reason.is_empty() { "违反平台规则" } else { ban.reason.as_str() }),
                    )
                    .await;
            }
            return Ok(());
        }
    }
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

    // 主体增量采集：Bot 管理员所在且已全量收录（F/E/D）的群，成员消息（含仅媒体）走同一入库管线。
    // 只归档，不影响群内搜索、封禁、验证与欢迎等原有行为。
    if is_group {
        let _ = crate::collector::archive_incoming_message(&ctx, &msg).await;
    }

    let Some(raw_text) = msg.text() else {
        return Ok(());
    };
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let uid = msg.from.as_ref().map(|u| u.id.0 as i64);

    // 系统级 BOT：私聊转发 @BotFather 的 Token 消息（或直接粘贴纯 Token / 复制整段 BotFather 文本）时，
    // 自动进入克隆绑定流程；无需「开始克隆」按钮，也不会再出现二层克隆提示页。
    if !is_group && ctx.owner_tg_uid.is_none() {
        if let Some(user_id) = uid {
            let forwarded = msg.forward_origin().is_some();
            if crate::sub_bot::looks_like_bot_token_submission(trimmed, forwarded) {
                ctx.inputs.remove(user_id);
                return clone_bot_flow(&bot, &ctx, &msg, user_id, trimmed).await;
            }
        }
    }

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
                        InputKind::RechargeAmount => {
                            set_recharge_return_order(&ctx, user_id, None).await;
                            "已取消充值。"
                        }
                        InputKind::SubmitTarget => "已取消收录申请。",
                        InputKind::ReportTarget => "已取消举报。",
                        InputKind::WithdrawRequest => "已取消提现申请。",
                        InputKind::CloneBotToken => "已取消克隆机器人。",
                        InputKind::AdOrderDraft => {
                            clear_ad_order_draft(&ctx, user_id).await;
                            "已取消广告下单。"
                        }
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
                // 确认阶段已脱离 PendingInput；仍允许 /cancel 清理广告下单草稿。
                if load_ad_order_draft(&ctx, user_id).await.is_some() {
                    clear_ad_order_draft(&ctx, user_id).await;
                    bot.send_message(msg.chat.id, "已取消广告下单。").await?;
                    return Ok(());
                }
            }
            if !trimmed.starts_with('/') {
                if let Some(input) = ctx.inputs.get(user_id) {
                    if input.is_expired(INPUT_TTL) {
                        ctx.inputs.remove(user_id);
                        if input.kind == InputKind::AdOrderDraft {
                            clear_ad_order_draft(&ctx, user_id).await;
                        }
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
                            InputKind::AdOrderDraft => {
                                return ad_order_flow(&bot, &ctx, &msg, user_id, trimmed).await;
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
                                    let return_order = take_recharge_return_order(&ctx, user_id).await;
                                    send_recharge_order(
                                        &bot,
                                        payment,
                                        msg.chat.id,
                                        user_id,
                                        cents,
                                        Some(MessageId(prompt_id)),
                                        return_order,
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
                    // 主体规范 ID：与 Web 镜像 / MTProto 抓取同一派生规则，不按 Telegram 会话 ID 另建一条。
                    let peer_id = sousou_core::peer_identity::peer_id_for_username(uname);
                    let existing = ctx.engine.storage.get_peer(peer_id).await.ok().flatten();
                    let peer = if let Some(mut peer) = existing {
                        // 同一主体已由采集侧建立：只刷新活跃字段，不覆盖已有评级/状态。
                        peer.member_count = members.min(i32::MAX as u32) as i32;
                        if let Some(title) = msg.chat.title() {
                            peer.title = title.to_string();
                        }
                        peer.last_message_at = Some(Utc::now());
                        peer.updated_at = Utc::now();
                        peer
                    } else {
                        TgPeer {
                            id: peer_id,
                            username: Some(uname.to_ascii_lowercase()),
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
                            status: PEER_STATUS_INDEXED.to_string(),
                            // 未走初筛/收录流程：不预置评级（评级由收录管线决定）。
                            tier: String::new(),
                            tier_since: None,
                            quality_score: 0.5,
                            resident_account_id: None,
                            last_crawled_msg_id: msg.id.0,
                            last_message_at: Some(Utc::now()),
                            updated_at: Utc::now(),
                        }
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
                "discover.categories" => render_discover_categories(&ctx, user_id, 0).await,
                "me.overview" => match try_render_tree_page(&ctx, user_id, &name, "me_overview").await {
                    Some(page) => page,
                    None => render_me_overview(&ctx, user_id, &name).await,
                },
                _ => start_page(&ctx).await,
            };
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page).await;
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
        if is_group {
            // "/start@bot add" after the user picked this group from a startgroup link;
            // onboarding itself happens in the my_chat_member handler.
            return Ok(());
        }

        if !payload.is_empty() {
            if let Ok(Some(token)) = ctx.engine.storage.get_traffic_token(payload).await {
                if token.is_usable(Utc::now()) {
                    let token_entry = EntryKind::from_code(&token.entry_kind)
                        .unwrap_or(EntryKind::DeepLink);
                    let start_actor = actor.clone().with_entry(
                        if matches!(token_entry, EntryKind::Legacy | EntryKind::AdminPreview) {
                            EntryKind::DeepLink
                        } else {
                            token_entry
                        },
                    );
                    let trace = TrafficRef::from_token(&token);
                    let placement = token
                        .meta
                        .get("placement")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let event = TrafficEvent::new(TRAFFIC_EVENT_BOT_START, &start_actor, &trace)
                        .with_attribution(AttributionLevel::Exact)
                        .with_surface("deep_link")
                        .with_target(&token.target_kind, token.target_ref.clone(), token.target_url.clone())
                        .with_placed(&placement, None)
                        .with_meta(serde_json::json!({ "purpose": token.purpose, "placement": placement }));
                    let _ = ctx.engine.storage.record_traffic_events(&[event]).await;

                    // 日报按钮：/start 同时记一次日报 click（真实用户 + 精确目标），与入队时的 served 形成漏斗。
                    if let Some(click) = sousou_core::digest::digest_click_event(
                        &token,
                        &start_actor,
                        &trace,
                        &placement,
                    ) {
                        let _ = ctx.engine.storage.record_traffic_events(&[click]).await;
                    }

                    match token.purpose_enum() {
                        Some(TrafficPurpose::SearchIntent) => {
                            let keyword = if !token.target_ref.trim().is_empty() {
                                token.target_ref.trim().to_string()
                            } else {
                                token
                                    .meta
                                    .get("keyword")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string()
                            };
                            if !keyword.is_empty() {
                                let search_actor = actor.clone().with_entry(EntryKind::DeepLink);
                                send_search(
                                    &bot,
                                    &ctx,
                                    &search_actor,
                                    Some(token.token.clone()),
                                    msg.chat.id,
                                    &keyword,
                                    &user_label(&msg),
                                    None,
                                )
                                .await?;
                                return Ok(());
                            }
                        }
                        Some(TrafficPurpose::Interpush)
                        | Some(TrafficPurpose::GroupJoin)
                        | Some(TrafficPurpose::DailyDigest) => {
                            let is_digest = token.purpose_enum() == Some(TrafficPurpose::DailyDigest);
                            let page = render_interpush_landing(&token);
                            let (text, kb) = crate::render_frame::page_parts_tracked(
                                &ctx,
                                &start_actor,
                                if is_digest { EntryKind::DeepLink } else { EntryKind::Interpush },
                                &trace,
                                page,
                            )
                            .await;
                            let _ = bot
                                .send_message(msg.chat.id, text)
                                .parse_mode(ParseMode::Html)
                                .disable_link_preview(true)
                                .reply_markup(kb)
                                .await;
                            let impression = TrafficEvent::new(
                                TRAFFIC_EVENT_IMPRESSION,
                                &start_actor,
                                &trace,
                            )
                            .with_attribution(AttributionLevel::Exact)
                            .with_surface(if is_digest { "daily_digest_landing" } else { "interpush_landing" })
                            .with_target(
                                if is_digest { token.target_kind.as_str() } else { "interpush" },
                                token.target_ref.clone(),
                                token.target_url.clone(),
                            );
                            let _ = ctx.engine.storage.record_traffic_events(&[impression]).await;
                            return Ok(());
                        }
                        Some(TrafficPurpose::GroupVerify) => {
                            match crate::group_modules::complete_group_verify(
                                &bot,
                                &ctx,
                                &token,
                                &start_actor,
                                "start",
                            )
                            .await
                            {
                                Ok(true) => {
                                    let _ = bot
                                        .send_message(msg.chat.id, "✅ 验证成功，已解除群内限制。")
                                        .await;
                                }
                                Ok(false) => {
                                    let _ = bot
                                        .send_message(
                                            msg.chat.id,
                                            "请确认你已加入目标群组/频道后再点击验证。",
                                        )
                                        .await;
                                }
                                Err(e) => warn!("group verify failed: {e}"),
                            }
                            return Ok(());
                        }
                        Some(TrafficPurpose::Referral) => {
                            if let Some(invitee_uid) = start_actor.tg_user_id {
                                if let Ok(inviter_uid) = token.target_ref.trim().parse::<i64>() {
                                    match attribute_referral(
                                        ctx.engine.storage.as_ref(),
                                        invitee_uid,
                                        inviter_uid,
                                        &ctx.endpoint.username,
                                    )
                                    .await
                                    {
                                        Ok(true) => info!(
                                            invitee = invitee_uid,
                                            inviter = inviter_uid,
                                            "referral attributed"
                                        ),
                                        Ok(false) => {}
                                        Err(e) => warn!("referral attribution failed: {e}"),
                                    }
                                }
                            }
                        }
                        Some(TrafficPurpose::CloneBot) => {
                            let target_ok = token.target_ref.trim().is_empty()
                                || token
                                    .target_ref
                                    .trim()
                                    .trim_start_matches('@')
                                    .eq_ignore_ascii_case(
                                        ctx.endpoint.username.trim().trim_start_matches('@'),
                                    );
                            if ctx.owner_tg_uid.is_none() && target_ok {
                                let uid_value = uid.unwrap_or(0);
                                let name = user_label(&msg);
                                let page = match try_render_tree_page(
                                    &ctx,
                                    uid_value,
                                    &name,
                                    crate::sub_bot::CLONE_BOT_PAGE,
                                )
                                .await
                                {
                                    Some(v) => v,
                                    None => crate::pages::render_me_clone_bot(&ctx),
                                };
                                let (text, kb) = crate::render_frame::page_parts_tracked(
                                    &ctx,
                                    &start_actor,
                                    start_actor.entry_kind,
                                    &trace,
                                    page,
                                )
                                .await;
                                bot.send_message(msg.chat.id, text)
                                    .parse_mode(ParseMode::Html)
                                    .disable_link_preview(true)
                                    .reply_markup(kb)
                                    .await?;
                                return Ok(());
                            }
                        }
                        _ => {}
                    }

                    let page = start_page(&ctx).await;
                    let (welcome, kb) = crate::render_frame::page_parts_tracked(
                        &ctx,
                        &start_actor,
                        start_actor.entry_kind,
                        &trace,
                        page,
                    )
                    .await;
                    bot.send_message(msg.chat.id, welcome)
                        .parse_mode(ParseMode::Html)
                        .reply_markup(kb)
                        .await?;
                    let hint = crate::menu::start_hint_text(&ctx).await;
                    let _ = bot
                        .send_message(msg.chat.id, hint)
                        .reply_markup(reply_keyboard_markup())
                        .await;
                    return Ok(());
                }
            }
        }

        // 旧深链迁移读取窗口（只读，不再签发）：q_ / a_。
        if let Some(qt) = payload.strip_prefix("q_") {
            if let Some(query) = ctx.engine.storage.get_query_token(qt).await.ok().flatten() {
                let deep_actor = actor.clone().with_entry(EntryKind::DeepLink);
                send_search(
                    &bot,
                    &ctx,
                    &deep_actor,
                    None,
                    msg.chat.id,
                    &query,
                    &user_label(&msg),
                    None,
                )
                .await?;
                return Ok(());
            }
        }
        if let (Some(invitee_uid), Some(inviter_uid)) = (uid, parse_start_referral(payload)) {
            match attribute_referral(
                ctx.engine.storage.as_ref(),
                invitee_uid,
                inviter_uid,
                &ctx.endpoint.username,
            )
            .await
            {
                Ok(true) => info!(
                    invitee = invitee_uid,
                    inviter = inviter_uid,
                    "referral attributed"
                ),
                Ok(false) => {}
                Err(e) => warn!("referral attribution failed: {e}"),
            }
        }

        let home_page = start_page(&ctx).await;
        let (welcome, kb) = crate::render_frame::page_parts_tracked(
            &ctx,
            &actor,
            actor.entry_kind,
            &TrafficRef::default(),
            home_page,
        )
        .await;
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
                let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page).await;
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
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), render_hot_page(&ctx, HotWindow::DEFAULT).await).await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(kb)
                .await?;
            return Ok(());
        }
        if command_args(trimmed, "/rank").is_some() {
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), render_rank_overview(&ctx).await).await;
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
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), render_me_invite(&ctx, user_id, "a:nav.start").await).await;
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
        send_recharge_order(&bot, payment, msg.chat.id, user_id, cents, None, None).await?;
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
        let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), render_group_config_page(&ctx, &current)).await;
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
        if name == "key" && !is_group {
            let arg = command_args(trimmed, "/key").unwrap_or("").trim().to_string();
            let page = if arg.is_empty() {
                render_keyword_ad_home(&ctx).await
            } else {
                render_keyword_rank_page(&ctx, uid.unwrap_or(0), &arg).await
            };
            let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page).await;
            bot.send_message(msg.chat.id, text)
                .parse_mode(ParseMode::Html)
                .disable_link_preview(true)
                .reply_markup(kb)
                .await?;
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
                    let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page).await;
                    bot.send_message(msg.chat.id, text)
                        .parse_mode(ParseMode::Html)
                        .reply_markup(kb)
                        .await?;
                }
            } else if !is_group && spec.published && spec.capability == "help.home" && name == "help" {
                // /help 已在上方分支处理。
            } else if !is_group && spec.published {
                // Ready 能力但无独立命令分支：回到对应菜单入口。
                let (text, kb) = crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), start_page(&ctx).await).await;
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
    send_search(&bot, &ctx, &actor, None, msg.chat.id, &query_text, &user_label(&msg), group).await?;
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
/// 结果/广告链接通过唯一 TrafficLinkBuilder 签发，渲染层不自行拼跳转 URL。
async fn send_search(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    actor: &ActorContext,
    initial_token: Option<String>,
    chat_id: ChatId,
    query_text: &str,
    user_name: &str,
    group: Option<(i64, MessageId, u32)>,
) -> std::result::Result<(), teloxide::RequestError> {
    let started = std::time::Instant::now();
    let uid = actor.tg_user_id.filter(|v| *v > 0);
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
            entry_kind: actor.entry_kind.as_str().to_string(),
            traffic_token: initial_token.clone(),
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
            ..Default::default()
        })
        .await
        .ok();
    let qid = if let Some(t) = &task {
        let unique = t.id.to_string();
        if let Err(e) = ctx.engine.storage.set_search_task_token(t.id, &unique).await {
            warn!("could not persist search task token: {e}");
        }
        unique
    } else {
        if let Err(e) = ctx.engine.storage.put_query_token(&base_token, query_text).await {
            warn!("could not persist fallback query token: {e}");
        }
        base_token.clone()
    };

    let req = SearchRequest {
        raw_query: query_text.to_string(),
        category_filter: None,
        video_filter: VideoSubFilter::All,
        facets: Default::default(),
        branch_filter: None,
        minor_filter: false,
        sort_mode: SortMode::Relevance,
        cursor: None,
        page_size: 8,
        tg_user_id: uid,
        source_group_id: group.map(|(gid, _, _)| gid),
        bot_profile: ctx.endpoint.profile_mode,
        bot_username: ctx.endpoint.username.clone(),
        explain: false,
        record_search_log: true,
        search_task_id: task.as_ref().map(|t| t.id),
        entry_kind: actor.entry_kind.as_str().to_string(),
        traffic_token: initial_token.clone(),
        identity_source: actor.identity_source.as_str().to_string(),
    };
    let trace = TrafficRef {
        traffic_token: initial_token.clone(),
        search_task_id: task.as_ref().map(|t| t.id),
        ..Default::default()
    };

    // 第三方搜索只作为采集适配器，不直接进入搜索结果页（当前不做搜索时聚合）。
    let search_result = ctx.engine.search(req.clone()).await;

    match search_result {
        Ok(resp) => {
            let builder = crate::render_frame::live_link_builder(ctx);
            let tracked = build_search_tracked_links(&resp, &req, actor, &trace, &builder).await;
            let page = render_search_page(
                &resp,
                &req,
                &qid,
                ctx.endpoint.companion_bot_username.as_deref(),
                Some(&tracked),
                if group.is_some() { PageContext::Group } else { PageContext::Private },
            );
            let (html, kb) = crate::render_frame::page_parts_tracked(
                ctx,
                actor,
                actor.entry_kind,
                &trace,
                page,
            )
            .await;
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

/// Bot 管理员增量采集：频道新帖 / 编辑帖统一走 collector 适配层（同一 doc_id upsert，天然幂等）。
async fn handle_channel_post(
    _bot: TgBot,
    msg: Message,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    if !msg.chat.is_channel() {
        return Ok(());
    }
    let _ = crate::collector::archive_incoming_message(&ctx, &msg).await;
    Ok(())
}

/// 群消息编辑：只做增量归档（同 doc_id upsert），不触发搜索 / 命令逻辑。
async fn handle_edited_message(
    _bot: TgBot,
    msg: Message,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    if msg.chat.is_group() || msg.chat.is_supergroup() {
        let _ = crate::collector::archive_incoming_message(&ctx, &msg).await;
    }
    Ok(())
}

/// 增量监听停止通知（统一通知层：bot_jobs + notify_templates）。
async fn notify_collector_stopped(ctx: &BotRuntimeContext, gs: &GroupSettings, reason: &str) {
    if gs.owner_tg_uid <= 0 {
        return;
    }
    let title = if gs.chat_title.trim().is_empty() {
        gs.chat_username
            .clone()
            .unwrap_or_else(|| format!("#{}", gs.chat_id))
    } else {
        gs.chat_title.clone()
    };
    crate::jobs::enqueue_notify(
        ctx.engine.storage.as_ref(),
        &ctx.endpoint.username,
        gs.owner_tg_uid,
        "collector_stopped",
        serde_json::json!({ "频道名": title, "原因": reason }),
        &format!("collector_stopped:{}:{}", gs.chat_id, Utc::now().timestamp()),
        None,
    )
    .await;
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
    // Telegram also sends my_chat_member when the bot is promoted/demoted; keep admin state,
    // permission snapshot and SubjectCollector state in sync.
    let bot_admin = upd.new_chat_member.is_present() && upd.new_chat_member.is_privileged();
    let perms = crate::collector::permission_snapshot(&upd.new_chat_member);
    let verified_at = Some(chrono::Utc::now());
    if left {
        if let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(chat.id.0).await {
            let was_admin = gs.bot_is_admin;
            gs.trigger_mode = "off".to_string();
            gs.bot_is_admin = false;
            gs.collector_state = sousou_core::collector::collector_state_after_membership(
                &gs.collector_state,
                was_admin,
                true,
                false,
                false,
            )
            .to_string();
            gs.bot_permissions = perms;
            gs.collector_verified_at = verified_at;
            let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
            if was_admin {
                notify_collector_stopped(&ctx, &gs, "机器人已被移出群组/频道").await;
            }
        }
        info!("@{} was removed from group {}", ctx.endpoint.username, chat.id.0);
        return Ok(());
    }
    let adder = upd.from.id.0 as i64;
    if joined {
        let actor = ActorContext::new(
            Some(adder),
            IdentitySource::ChatMemberUpdate,
            ctx.bot_id,
            ctx.endpoint.username.clone(),
            Some(chat.id.0),
            if is_channel {
                ChatKind::Channel
            } else if chat.is_supergroup() {
                ChatKind::Supergroup
            } else {
                ChatKind::Group
            },
            EntryKind::GroupModule,
            upd.from.full_name(),
        );
        let mut event = TrafficEvent::new(TRAFFIC_EVENT_BOT_ADDED, &actor, &TrafficRef::default())
            .with_attribution(AttributionLevel::Direct)
            .with_surface("my_chat_member")
            .with_target("chat", chat.id.0.to_string(), "")
            .with_meta(serde_json::json!({
                "chat_title": chat.title().unwrap_or(""),
                "bot_username": ctx.endpoint.username,
            }));
        event.source_chat_id = Some(chat.id.0);
        event.source_group_id = Some(chat.id.0);
        let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
    }
    let adder_is_admin = is_chat_admin(&bot, chat.id, adder).await;
    let mut gs = ensure_group_settings(&bot, &ctx, chat, adder_is_admin.then_some(adder)).await;
    let was_admin = gs.bot_is_admin;
    let full_collected = match gs.chat_username.as_deref() {
        Some(uname) if !uname.trim().is_empty() => ctx
            .engine
            .storage
            .find_peer_by_username(uname)
            .await
            .ok()
            .flatten()
            .is_some_and(|p| p.is_full_collected()),
        _ => false,
    };
    let new_state = sousou_core::collector::collector_state_after_membership(
        &gs.collector_state,
        was_admin,
        false,
        bot_admin,
        full_collected,
    )
    .to_string();
    let perms_changed = gs.bot_permissions != perms;
    if gs.bot_is_admin != bot_admin
        || gs.collector_state != new_state
        || perms_changed
        || gs.collector_verified_at.is_none()
    {
        gs.bot_is_admin = bot_admin;
        gs.collector_state = new_state;
        gs.bot_permissions = perms;
        gs.collector_verified_at = verified_at;
        let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
    }
    if was_admin && !bot_admin {
        notify_collector_stopped(&ctx, &gs, "机器人被取消管理员权限").await;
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

/// 群/频道成员状态变化：只在 Bot 有管理员权限时由 Telegram 推送；记录精确 joined/left。
async fn handle_chat_member(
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
    if !(chat.is_group() || chat.is_supergroup() || chat.is_channel()) {
        return Ok(());
    }
    let user = &upd.new_chat_member.user;
    if user.is_bot {
        return Ok(());
    }
    let joined = upd.new_chat_member.is_present() && !upd.old_chat_member.is_present();
    let left = !upd.new_chat_member.is_present() && upd.old_chat_member.is_present();
    if !joined && !left {
        return Ok(());
    }
    let uid = user.id.0 as i64;
    let actor = ActorContext::new(
        Some(uid),
        IdentitySource::ChatMemberUpdate,
        ctx.bot_id,
        ctx.endpoint.username.clone(),
        Some(chat.id.0),
        if chat.is_channel() {
            ChatKind::Channel
        } else if chat.is_supergroup() {
            ChatKind::Supergroup
        } else {
            ChatKind::Group
        },
        EntryKind::GroupModule,
        user.full_name(),
    );
    let mut trace = TrafficRef::default();
    let mut meta = serde_json::json!({
        "via_join_request": upd.via_join_request,
        "via_chat_folder_invite_link": upd.via_chat_folder_invite_link,
    });
    if let Some(link) = &upd.invite_link {
        meta["invite_link"] = serde_json::json!(link.invite_link);
        if let Some(name) = &link.name {
            meta["invite_name"] = serde_json::json!(name);
        }
        if let Ok(Some(token)) = ctx
            .engine
            .storage
            .find_traffic_token_by_target("group_join", &link.invite_link)
            .await
        {
            trace = TrafficRef::from_token(&token);
        }
    }
    let event_type = if joined {
        TRAFFIC_EVENT_JOINED
    } else {
        TRAFFIC_EVENT_LEFT
    };
    let mut event = TrafficEvent::new(event_type, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface("chat_member")
        .with_target("chat", chat.id.0.to_string(), "")
        .with_meta(meta)
        .with_dedupe(format!(
            "member:{event_type}:{}:{}:{}",
            chat.id.0,
            uid,
            upd.date.timestamp()
        ));
    event.source_chat_id = Some(chat.id.0);
    event.source_group_id = Some(chat.id.0);
    let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
    Ok(())
}

/// 入群申请：记录精确 join_request；若 group_security:<chat_id>.auto_approve_join = true 则自动批准。
async fn handle_chat_join_request(
    bot: TgBot,
    req: teloxide::types::ChatJoinRequest,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let chat = &req.chat;
    if !(chat.is_group() || chat.is_supergroup() || chat.is_channel()) || req.from.is_bot {
        return Ok(());
    }
    let actor = ActorContext::new(
        Some(req.from.id.0 as i64),
        IdentitySource::ChatJoinRequest,
        ctx.bot_id,
        ctx.endpoint.username.clone(),
        Some(chat.id.0),
        if chat.is_channel() {
            ChatKind::Channel
        } else if chat.is_supergroup() {
            ChatKind::Supergroup
        } else {
            ChatKind::Group
        },
        EntryKind::GroupModule,
        req.from.full_name(),
    );
    let mut trace = TrafficRef::default();
    let mut meta = serde_json::json!({ "bio": req.bio });
    if let Some(link) = &req.invite_link {
        meta["invite_link"] = serde_json::json!(link.invite_link);
        if let Some(name) = &link.name {
            meta["invite_name"] = serde_json::json!(name);
        }
        if let Ok(Some(token)) = ctx
            .engine
            .storage
            .find_traffic_token_by_target("group_join", &link.invite_link)
            .await
        {
            trace = TrafficRef::from_token(&token);
        }
    }
    let mut event = TrafficEvent::new(TRAFFIC_EVENT_JOIN_REQUEST, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface("chat_join_request")
        .with_target("chat", chat.id.0.to_string(), "")
        .with_meta(meta)
        .with_dedupe(format!(
            "join_request:{}:{}:{}",
            chat.id.0,
            req.from.id.0,
            req.date.timestamp()
        ));
    event.source_chat_id = Some(chat.id.0);
    event.source_group_id = Some(chat.id.0);
    let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
    let auto_approve = ctx
        .engine
        .storage
        .get_setting(&format!("group_security:{}", chat.id.0))
        .await
        .ok()
        .flatten()
        .and_then(|v| v.get("auto_approve_join").and_then(|b| b.as_bool()))
        .unwrap_or(false);
    if auto_approve {
        let _ = bot.approve_chat_join_request(chat.id, req.from.id).await;
    }
    Ok(())
}

/// Inline feedback (enable with BotFather /setinlinefeedback): the result a user
/// actually picked is a click signal for ranking.
async fn handle_chosen_inline_result(
    r: ChosenInlineResult,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx);
    let mut doc_id: Option<String> = None;
    let mut trace = TrafficRef::default();
    if let Some(token_str) = r.result_id.strip_prefix("t:") {
        if let Ok(Some(row)) = ctx.engine.storage.get_traffic_token(token_str).await {
            if row.purpose == TrafficPurpose::ResultOpen.as_str() {
                doc_id = Some(row.target_ref.clone());
                trace = TrafficRef::from_token(&row);
            }
        }
    }
    if doc_id.is_none() {
        doc_id = r.result_id.strip_prefix("d:").map(str::to_string);
    }
    if let Some(doc_id) = doc_id {
        if let Ok(Some(doc)) = ctx.engine.storage.get_document(&doc_id).await {
            let _ = ctx
                .engine
                .storage
                .record_click(&doc.doc_id, Some(r.from.id.0 as i64), doc.doc_kind)
                .await;
            let actor = ActorContext::new(
                Some(r.from.id.0 as i64),
                IdentitySource::TelegramChosenInlineResult,
                ctx.bot_id,
                ctx.endpoint.username.clone(),
                None,
                ChatKind::Unknown,
                EntryKind::InlineQuery,
                r.from.full_name(),
            );
            let mut event = TrafficEvent::new(TRAFFIC_EVENT_CLICK, &actor, &trace)
                .with_attribution(AttributionLevel::Direct)
                .with_surface("inline_query")
                .with_target("doc", doc.doc_id.clone(), doc.url.clone());
            event.source_chat_id = None;
            let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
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
    // Bot API 10.5：系统级 BOT 用自身 Token 自动开启 Bot Management Mode（克隆页「点击此处」快捷创建依赖它）。
    if let Err(e) = crate::managed_bots::enable_management_mode(token).await {
        tracing::warn!(error = %e, "enable Bot Management Mode failed");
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

    // Telegram inline 的 `offset` 直接携带我们签发的版本化游标（首页为空字符串）。
    let cursor = if q.offset.trim().is_empty() {
        None
    } else {
        Some(q.offset.clone())
    };
    let actor = ActorContext::new(
        Some(q.from.id.0 as i64),
        IdentitySource::TelegramInlineQuery,
        ctx.bot_id,
        ctx.endpoint.username.clone(),
        None,
        ChatKind::Unknown,
        EntryKind::InlineQuery,
        q.from.full_name(),
    );
    let req = SearchRequest {
        raw_query: query_str.to_string(),
        cursor,
        page_size: 20,
        tg_user_id: Some(q.from.id.0 as i64),
        bot_profile: ctx.endpoint.profile_mode,
        bot_username: ctx.endpoint.username.clone(),
        record_search_log: false,
        entry_kind: EntryKind::InlineQuery.as_str().to_string(),
        traffic_token: None,
        identity_source: IdentitySource::TelegramInlineQuery.as_str().to_string(),
        ..Default::default()
    };

    let Ok(resp) = ctx.engine.search(req).await else {
        return Ok(());
    };
    let builder = crate::render_frame::live_link_builder(&ctx);
    let query_norm = normalize_keyword(query_str);
    let mut result_tokens: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for hit in &resp.hits {
        let d = &hit.document;
        if let Ok(token) = builder
            .mint_token(
                &actor,
                &TrafficRef::default(),
                TrafficPurpose::ResultOpen,
                "doc",
                &d.doc_id,
                &d.url,
                EntryKind::InlineQuery,
                serde_json::json!({ "query_norm": query_norm, "surface": "inline_query" }),
            )
            .await
        {
            result_tokens.insert(d.doc_id.clone(), token.token);
        }
    }
    let start_param = match builder
        .search_deep_link(&actor, &TrafficRef::default(), query_str, EntryKind::InlineQuery, "")
        .await
        .ok()
        .flatten()
        .and_then(|url| url.split("start=").nth(1).map(str::to_string))
    {
        Some(param) => param,
        None => {
            let token = query_token(query_str);
            let _ = ctx.engine.storage.put_query_token(&token, query_str).await;
            format!("q_{token}")
        }
    };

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
            let href = d.url.clone();
            let msg_html = format!(
                "{} <a href=\"{}\">{}</a>\n<i>{}</i>",
                d.doc_kind.icon(),
                escape_html(&href),
                escape_html(&title),
                escape_html(&desc)
            );
            // 结果 id 携带统一 traffic token（`t:<token>`，36 字节），chosen_inline_result 据此拿到链路。
            let id = result_tokens
                .get(&d.doc_id)
                .map(|token| format!("t:{token}"))
                .unwrap_or_else(|| {
                    if d.doc_id.len() <= 62 {
                        format!("d:{}", d.doc_id)
                    } else {
                        format!("h:{}", query_token(&d.doc_id))
                    }
                });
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
            kind: InlineQueryResultsButtonKind::StartParameter(start_param),
        });
    if let Some(next) = resp.next_cursor.as_deref() {
        answer = answer.next_offset(next.to_string());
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
    return_order: Option<i64>,
) -> std::result::Result<(), teloxide::RequestError> {
    match payment.create_order(user_id, cents).await {
        Ok(order) => {
            let url = order.payment_url.clone().unwrap_or_default();
            let mut rows = Vec::new();
            if let Ok(parsed) = Url::parse(&url) {
                rows.push(vec![InlineKeyboardButton::url("💳 打开收银台", parsed)]);
            }
            if let Some(order_id) = return_order {
                rows.push(vec![InlineKeyboardButton::callback(
                    "↩️ 返回广告订单",
                    format!("a:ads.center:order:{order_id}"),
                )]);
            }
            let expires = order
                .expires_at
                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_else(|| "以收银台显示为准".to_string());
            let text = format!(
                "🧾 <b>支付订单已创建</b>\n订单号：<code>{}</code>\n金额：<code>${:.2}</code>\n到期：{}\n\n支付成功后会自动记入营销余额，可在「我的」菜单查看。",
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
        // 审核记录以主体规范 ID 为主键（与 TgPeer.id / 文档 peer_id / 采集侧一致），
        // Telegram 真实会话 ID 只留在 GroupSettings 里供 Bot API 调用。
        let peer_id = sousou_core::peer_identity::peer_id_for_username(username);
        let full_collected = ctx
            .engine
            .storage
            .find_peer_by_username(username)
            .await
            .ok()
            .flatten()
            .is_some_and(|p| p.is_full_collected());
        if let Ok(Some(mut gs)) = ctx.engine.storage.get_group_settings(chat_id.0).await {
            if !gs.bot_is_admin {
                gs.bot_is_admin = true;
                gs.collector_state = if full_collected {
                    SubjectCollector::ACTIVE.to_string()
                } else {
                    SubjectCollector::INACTIVE.to_string()
                };
                gs.collector_verified_at = Some(Utc::now());
                let _ = ctx.engine.storage.upsert_group_settings(&gs).await;
            }
        }

        let existing = ctx
            .engine
            .storage
            .get_admission_review_by_chat(peer_id)
            .await
            .ok()
            .flatten();
        if let Some(existing) = existing {
            if existing.flow_status == "approved" || !existing.tier.is_empty() {
                bot.send_message(msg.chat.id, "ℹ️ 该群组/频道已经收录，无需重复提交。").await?;
                return Ok(());
            }
            if existing.flow_status == "pending_review" || existing.flow_status == "pending_rating" {
                bot.send_message(
                    msg.chat.id,
                    "⏳ 该群组/频道已提交收录申请，正在等待审核；期间请保持机器人为管理员。",
                )
                .await?;
                return Ok(());
            }
        }

        let review = match ctx
            .engine
            .storage
            .upsert_admission_review(&AdmissionReview {
                id: 0,
                chat_id: peer_id,
                chat_username: Some(username.to_string()),
                chat_title: chat_title.clone(),
                kind: if is_channel { "channel" } else { "group" }.to_string(),
                origin: "user_submit".to_string(),
                submitted_by: uid,
                member_count: members,
                bot_admin: true,
                flow_status: "pending_review".to_string(),
                tier: String::new(),
                tier_since: None,
                review_note: String::new(),
                reviewed_by: None,
                reviewed_at: None,
                created_at: None,
                updated_at: None,
                source_bot_username: ctx.endpoint.username.clone(),
                ai_result: serde_json::json!({}),
                human_result: serde_json::json!({}),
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

// ---------------------------------------------------------------------------
// 营销中心 · 广告下单（ad_slots → ad_orders，统一状态机）
// ---------------------------------------------------------------------------

const AD_ORDER_DRAFT_PREFIX: &str = "ad_order_draft:";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AdOrderFlowState {
    slot_id: i64,
    request_key: String,
    step: String,
    title: String,
    target_url: String,
    keyword: String,
    match_mode: String,
    target_chat: String,
    content: String,
    /// 非空表示这是对已有订单的支付后创意编辑，不创建新订单。
    #[serde(default)]
    edit_order_id: Option<i64>,
}

fn ad_order_draft_key(uid: i64) -> String {
    format!("{AD_ORDER_DRAFT_PREFIX}{uid}")
}

async fn load_ad_order_draft(ctx: &BotRuntimeContext, uid: i64) -> Option<AdOrderFlowState> {
    let value = ctx
        .engine
        .storage
        .get_setting(&ad_order_draft_key(uid))
        .await
        .ok()
        .flatten()?;
    if value.is_null() || value.as_object().is_some_and(|o| o.is_empty()) {
        return None;
    }
    serde_json::from_value(value).ok()
}

async fn save_ad_order_draft(ctx: &BotRuntimeContext, uid: i64, state: &AdOrderFlowState) -> bool {
    let Ok(value) = serde_json::to_value(state) else {
        return false;
    };
    ctx.engine
        .storage
        .put_setting(&ad_order_draft_key(uid), &value)
        .await
        .is_ok()
}

pub(crate) async fn clear_ad_order_draft(ctx: &BotRuntimeContext, uid: i64) {
    let _ = ctx
        .engine
        .storage
        .put_setting(&ad_order_draft_key(uid), &serde_json::json!({}))
        .await;
}

fn ad_order_step_before_external(slot: &AdSlot) -> &'static str {
    if ad_kind_is_external(&slot.kind) {
        if slot.target_chat.trim().is_empty() {
            "target_chat"
        } else {
            "content"
        }
    } else {
        "confirm"
    }
}

fn ad_order_step_after_keyword(slot: &AdSlot, keyword: &str) -> &'static str {
    if !keyword.trim().is_empty() && ad_kind_uses_keyword(&slot.kind) {
        "match_mode"
    } else {
        ad_order_step_before_external(slot)
    }
}

fn ad_order_cancel_markup(request_key: &str) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
        "取消下单",
        format!("a:ads.center:cancel:{request_key}"),
    )]])
}

fn ad_order_prompt(step: &str, slot: &AdSlot, state: &AdOrderFlowState) -> String {
    let editing = state.edit_order_id.is_some();
    let body = match step {
        "title" if editing => "✏️ <b>修改广告创意 · 标题</b>\n\n请输入广告标题（1–80 字）：".to_string(),
        "title" => "📝 <b>广告下单 · 标题</b>\n\n请输入广告标题（1–80 字）：".to_string(),
        "url" if editing => "✏️ <b>修改广告创意 · 链接</b>\n\n请输入跳转链接（以 http:// 或 https:// 开头）：".to_string(),
        "url" => "🔗 <b>广告下单 · 链接</b>\n\n请输入跳转链接（以 http:// 或 https:// 开头）：".to_string(),
        "keyword" if ad_kind_requires_keyword(&slot.kind) => {
            format!(
                "🔑 <b>广告下单 · 关键词</b>\n\n请输入「{}」的触发关键词/品牌词：",
                html_escape(ad_kind_label(&slot.kind))
            )
        }
        "keyword" => "🔑 <b>广告下单 · 关键词（可选）</b>\n\n请输入触发关键词；发送 <code>-</code> 表示全站投放：".to_string(),
        "match_mode" => {
            let current = if state.match_mode == "exact" { "精确匹配" } else { "模糊匹配" };
            format!(
                "🎯 <b>广告下单 · 匹配方式</b>\n\n当前：{current}\n发送 <code>1</code> 使用模糊匹配，<code>2</code> 使用精确匹配："
            )
        }
        "target_chat" => "📌 <b>广告下单 · 投放目标</b>\n\n请输入目标群/频道的数字 ID 或 @用户名：".to_string(),
        "content" => "✍️ <b>广告下单 · 文案（可选）</b>\n\n请输入广告文案；发送 <code>-</code> 跳过：".to_string(),
        _ => "🧾 <b>请确认广告订单</b>".to_string(),
    };
    format!("{body}\n\n发送 /cancel 或点下方按钮取消。")
}

fn ad_order_confirm_text(slot: &AdSlot, state: &AdOrderFlowState, wallet: &WalletAccount) -> String {
    let mut lines = vec![
        "🧾 <b>请确认广告订单</b>\n".to_string(),
        format!("广告位：{}", html_escape(&slot.name)),
        format!("类型：{}", html_escape(ad_kind_label(&slot.kind))),
        format!("标题：{}", html_escape(&state.title)),
        format!("链接：{}", html_escape(&state.target_url)),
    ];
    if !state.keyword.trim().is_empty() {
        let mode = if state.match_mode == "exact" { "精确匹配" } else { "模糊匹配" };
        lines.push(format!(
            "关键词：{}（{mode}）",
            html_escape(state.keyword.trim())
        ));
    } else if ad_kind_uses_keyword(&slot.kind) {
        lines.push("关键词：全站投放".to_string());
    }
    if ad_kind_is_external(&slot.kind) {
        let target = if state.target_chat.trim().is_empty() {
            slot.target_chat.trim()
        } else {
            state.target_chat.trim()
        };
        lines.push(format!("投放目标：{}", html_escape(target)));
        if !state.content.trim().is_empty() {
            lines.push(format!("广告文案：{}", html_escape(state.content.trim())));
        }
    }
    lines.push(format!("投放时长：{} 天", slot.duration_days));
    lines.push(format!("应付金额：<code>{} USDT</code>", fmt_usdt2(slot.price_cents)));
    lines.push(format!("当前营销余额：<code>{} USDT</code>", fmt_usdt2(wallet.ad_balance_cents)));
    lines.push("\n提交订单后可在订单确认页支付；余额不足时先充值，返回订单即可继续支付。".to_string());
    lines.push("支付后进入人工审核；驳回时全额退回营销余额。".to_string());
    lines.join("\n")
}

fn ad_order_edit_confirm_text(state: &AdOrderFlowState) -> String {
    format!(
        "✏️ <b>确认修改广告创意</b>\n\n订单编号：<code>#{}</code>\n标题：{}\n链接：{}\n\n保存后立即回到订单页，不会重新扣款；若订单仍在审核前，将按新创意进入审核。",
        state.edit_order_id.unwrap_or(0),
        html_escape(&state.title),
        html_escape(&state.target_url),
    )
}

async fn send_ad_order_prompt(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat_id: ChatId,
    uid: i64,
    slot: &AdSlot,
    state: &AdOrderFlowState,
) -> std::result::Result<(), teloxide::RequestError> {
    ctx.inputs.remove(uid);
    if state.step == "confirm" {
        let wallet = ctx.engine.storage.get_wallet(uid).await.unwrap_or_default();
        let text = if state.edit_order_id.is_some() {
            ad_order_edit_confirm_text(state)
        } else {
            ad_order_confirm_text(slot, state, &wallet)
        };
        let submit_label = if state.edit_order_id.is_some() {
            "📝 保存修改"
        } else {
            "📝 提交订单"
        };
        let markup = InlineKeyboardMarkup::new(vec![vec![
            InlineKeyboardButton::callback(
                submit_label,
                format!("a:ads.center:confirm:{}", state.request_key),
            ),
            InlineKeyboardButton::callback(
                "取消",
                format!("a:ads.center:cancel:{}", state.request_key),
            ),
        ]]);
        bot.send_message(chat_id, text)
            .parse_mode(ParseMode::Html)
            .disable_link_preview(true)
            .reply_markup(markup)
            .await?;
        return Ok(());
    }
    let text = ad_order_prompt(&state.step, slot, state);
    let sent = bot
        .send_message(chat_id, text)
        .parse_mode(ParseMode::Html)
        .disable_link_preview(true)
        .reply_markup(ad_order_cancel_markup(&state.request_key))
        .await?;
    ctx.inputs.prune(INPUT_TTL);
    ctx.inputs.set(
        uid,
        PendingInput::new(InputKind::AdOrderDraft, chat_id.0, sent.id.0),
    );
    Ok(())
}

async fn answer_ad_order_alert(bot: &TgBot, q: &CallbackQuery, text: impl Into<String>) {
    let _ = bot
        .answer_callback_query(q.id.clone())
        .text(text.into())
        .show_alert(true)
        .await;
}

pub(crate) async fn ad_order_start(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    slot_id: i64,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let Some(message) = q.regular_message() else {
        answer_ad_order_alert(bot, q, "请私聊机器人购买广告。").await;
        return Ok(());
    };
    if !message.chat.is_private() {
        answer_ad_order_alert(bot, q, "请私聊机器人购买广告。").await;
        return Ok(());
    }
    let Some(slot) = ctx.engine.storage.get_ad_slot(slot_id).await.ok().flatten() else {
        answer_ad_order_alert(bot, q, "广告位不存在或已下线。").await;
        return Ok(());
    };
    if !slot.enabled {
        answer_ad_order_alert(bot, q, "该广告位暂未开放购买。").await;
        return Ok(());
    }
    // 不再在进入下单向导前拦截余额：先完成订单，再在订单确认页按余额显示立即支付 / 立即充值。
    let state = AdOrderFlowState {
        slot_id: slot.id,
        request_key: uuid::Uuid::new_v4().to_string(),
        step: "title".to_string(),
        match_mode: "broad".to_string(),
        ..Default::default()
    };
    if !save_ad_order_draft(ctx, uid, &state).await {
        answer_ad_order_alert(bot, q, "下单会话保存失败，请稍后重试。").await;
        return Ok(());
    }
    let _ = bot.answer_callback_query(q.id.clone()).await;
    send_ad_order_prompt(bot, ctx, message.chat.id, uid, &slot, &state).await?;
    Ok(())
}

pub(crate) async fn ad_order_cancel(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    expected_key: Option<&str>,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    if let (Some(expected), Some(state)) = (
        expected_key.filter(|k| !k.is_empty()),
        load_ad_order_draft(ctx, uid).await,
    ) {
        if state.request_key != expected {
            answer_ad_order_alert(bot, q, "该下单会话已失效，请使用最新消息。").await;
            return Ok(());
        }
    }
    ctx.inputs.remove(uid);
    clear_ad_order_draft(ctx, uid).await;
    let _ = bot.answer_callback_query(q.id.clone()).await;
    if let Some(message) = q.regular_message() {
        let markup = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
            "↩️ 广告中心",
            "a:ads.center",
        )]]);
        let _ = bot
            .edit_message_text(message.chat.id, message.id, "已取消广告下单。")
            .reply_markup(markup)
            .await;
    }
    Ok(())
}

/// 支付后 / 审核前编辑已有订单创意：复用 ad_orders 的 title/target_url/content，不新建订单。
pub(crate) async fn ad_order_creative_start(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    order_id: i64,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let Some(message) = q.regular_message() else {
        answer_ad_order_alert(bot, q, "请私聊机器人修改广告创意。").await;
        return Ok(());
    };
    if !message.chat.is_private() {
        answer_ad_order_alert(bot, q, "请私聊机器人修改广告创意。").await;
        return Ok(());
    }
    let Some(order) = ctx
        .engine
        .storage
        .get_ad_order(order_id)
        .await
        .ok()
        .flatten()
        .filter(|o| o.owner_tg_uid == uid)
    else {
        answer_ad_order_alert(bot, q, "订单不存在或无权查看。").await;
        return Ok(());
    };
    if !matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
        answer_ad_order_alert(bot, q, "订单已进入投放或终结，不能修改创意。").await;
        return Ok(());
    }
    let Some(slot) = ctx.engine.storage.get_ad_slot(order.slot_id).await.ok().flatten() else {
        answer_ad_order_alert(bot, q, "广告位不存在或已下线。").await;
        return Ok(());
    };
    let state = AdOrderFlowState {
        slot_id: order.slot_id,
        request_key: format!("edit:{}", order.id),
        step: "title".to_string(),
        title: order.title,
        target_url: order.target_url,
        keyword: order.keyword,
        match_mode: order.match_mode,
        target_chat: order.target_chat,
        content: order.content,
        edit_order_id: Some(order.id),
    };
    if !save_ad_order_draft(ctx, uid, &state).await {
        answer_ad_order_alert(bot, q, "编辑会话保存失败，请稍后重试。").await;
        return Ok(());
    }
    let _ = bot.answer_callback_query(q.id.clone()).await;
    send_ad_order_prompt(bot, ctx, message.chat.id, uid, &slot, &state).await?;
    Ok(())
}

pub(crate) async fn ad_order_confirm(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    expected_key: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let Some(message) = q.regular_message() else {
        answer_ad_order_alert(bot, q, "请私聊机器人完成广告下单。").await;
        return Ok(());
    };
    if !message.chat.is_private() {
        answer_ad_order_alert(bot, q, "请私聊机器人完成广告下单。").await;
        return Ok(());
    }
    let Some(state) = load_ad_order_draft(ctx, uid).await else {
        answer_ad_order_alert(bot, q, "下单会话已失效，请重新选择广告位。").await;
        return Ok(());
    };
    if !expected_key.is_empty() && state.request_key != expected_key {
        answer_ad_order_alert(bot, q, "该确认按钮已失效，请使用最新的确认消息。").await;
        return Ok(());
    }
    if state.step != "confirm" {
        answer_ad_order_alert(bot, q, "请先完成当前下单步骤。").await;
        return Ok(());
    }
    let Some(slot) = ctx.engine.storage.get_ad_slot(state.slot_id).await.ok().flatten() else {
        clear_ad_order_draft(ctx, uid).await;
        answer_ad_order_alert(bot, q, "广告位不存在或已下线。").await;
        return Ok(());
    };
    if let Some(order_id) = state.edit_order_id {
        ctx.inputs.remove(uid);
        clear_ad_order_draft(ctx, uid).await;
        match ctx
            .engine
            .storage
            .update_ad_order_creative(
                order_id,
                uid,
                &state.title,
                &state.target_url,
                &state.content,
            )
            .await
        {
            Ok(Some(_)) => {
                let _ = bot.answer_callback_query(q.id.clone()).await;
                if let Some(page) = render_ad_order_page(ctx, uid, order_id).await {
                    let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                    show_callback_page(bot, q, &text, kb).await;
                } else {
                    answer_ad_order_alert(bot, q, "创意已保存，但订单页暂时无法显示。").await;
                }
            }
            Ok(None) => answer_ad_order_alert(bot, q, "订单不存在或无权查看。").await,
            Err(e) => answer_ad_order_alert(bot, q, format!("保存失败：{e}")).await,
        }
        return Ok(());
    }
    let draft = AdOrderDraft {
        slot_id: slot.id,
        request_key: state.request_key.clone(),
        title: state.title.clone(),
        target_url: state.target_url.clone(),
        keyword: state.keyword.clone(),
        content: state.content.clone(),
        match_mode: state.match_mode.clone(),
        is_nsfw: false,
        target_chat: state.target_chat.clone(),
        rank_position: None,
        ..Default::default()
    };
    match ctx.engine.storage.create_ad_order(uid, &draft).await {
        Ok(order) => {
            ctx.inputs.remove(uid);
            clear_ad_order_draft(ctx, uid).await;
            if let Some(page) = render_ad_order_page(ctx, uid, order.id).await {
                let _ = bot.answer_callback_query(q.id.clone()).await;
                let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                show_callback_page(bot, q, &text, kb).await;
            } else {
                answer_ad_order_alert(bot, q, "订单已创建，但订单页暂时无法显示，请返回广告中心查看。").await;
            }
        }
        Err(e) => {
            ctx.inputs.remove(uid);
            clear_ad_order_draft(ctx, uid).await;
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let text = format!(
                "❌ <b>下单失败</b>\n\n{}\n\n请返回广告中心重新选择广告位。",
                html_escape(&e.to_string())
            );
            let markup = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
                "↩️ 广告中心",
                "a:ads.center",
            )]]);
            let _ = bot
                .edit_message_text(message.chat.id, message.id, text)
                .parse_mode(ParseMode::Html)
                .reply_markup(markup)
                .await;
        }
    }
    Ok(())
}

/// 待支付订单点击「立即支付」：统一调用 `pay_ad_order`，余额不足时刷新订单页显示「立即充值」。
pub(crate) async fn ad_order_pay(
    bot: &TgBot,
    q: &CallbackQuery,
    ctx: &BotRuntimeContext,
    order_id: i64,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let Some(message) = q.regular_message() else {
        answer_ad_order_alert(bot, q, "请私聊机器人完成广告支付。").await;
        return Ok(());
    };
    if !message.chat.is_private() {
        answer_ad_order_alert(bot, q, "请私聊机器人完成广告支付。").await;
        return Ok(());
    }
    match ctx.engine.storage.pay_ad_order(order_id, uid).await {
        Ok(_) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            if let Some(page) = render_ad_order_page(ctx, uid, order_id).await {
                let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                show_callback_page(bot, q, &text, kb).await;
            } else {
                answer_ad_order_alert(bot, q, "订单不存在或已失效。").await;
            }
        }
        Err(SousouError::InsufficientBalance { required, available }) => {
            answer_ad_order_alert(
                bot,
                q,
                format!(
                    "营销余额不足：需要 {} USDT，当前 {} USDT，请先充值。",
                    fmt_usdt2(required),
                    fmt_usdt2(available)
                ),
            )
            .await;
            if let Some(page) = render_ad_order_page(ctx, uid, order_id).await {
                let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                show_callback_page(bot, q, &text, kb).await;
            }
        }
        Err(e) => {
            answer_ad_order_alert(bot, q, format!("支付失败：{}", e)).await;
            if let Some(page) = render_ad_order_page(ctx, uid, order_id).await {
                let (text, kb) = crate::render_frame::page_parts_for_callback(ctx, q, page).await;
                show_callback_page(bot, q, &text, kb).await;
            }
        }
    }
    Ok(())
}

const AD_RECHARGE_RETURN_PREFIX: &str = "ad_recharge_return:";

pub(crate) async fn set_recharge_return_order(
    ctx: &BotRuntimeContext,
    uid: i64,
    order_id: Option<i64>,
) {
    let key = format!("{AD_RECHARGE_RETURN_PREFIX}{uid}");
    let value = order_id.map(|id| serde_json::json!(id)).unwrap_or(serde_json::json!(null));
    let _ = ctx.engine.storage.put_setting(&key, &value).await;
}

pub(crate) async fn take_recharge_return_order(ctx: &BotRuntimeContext, uid: i64) -> Option<i64> {
    let key = format!("{AD_RECHARGE_RETURN_PREFIX}{uid}");
    let value = ctx.engine.storage.get_setting(&key).await.ok().flatten();
    let _ = ctx
        .engine
        .storage
        .put_setting(&key, &serde_json::json!(null))
        .await;
    value.and_then(|v| v.as_i64())
}

async fn ad_order_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    uid: i64,
    raw: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let Some(mut state) = load_ad_order_draft(ctx, uid).await else {
        ctx.inputs.remove(uid);
        bot.send_message(msg.chat.id, "广告下单会话已失效，请返回广告中心重新选择。")
            .await?;
        return Ok(());
    };
    let Some(slot) = ctx.engine.storage.get_ad_slot(state.slot_id).await.ok().flatten() else {
        ctx.inputs.remove(uid);
        clear_ad_order_draft(ctx, uid).await;
        bot.send_message(msg.chat.id, "广告位不存在或已下线。").await?;
        return Ok(());
    };
    if !slot.enabled {
        ctx.inputs.remove(uid);
        clear_ad_order_draft(ctx, uid).await;
        bot.send_message(msg.chat.id, "该广告位暂未开放购买。").await?;
        return Ok(());
    }
    let text = raw.trim();
    let mut error: Option<&'static str> = None;
    match state.step.as_str() {
        "title" => {
            if text.is_empty() || text.chars().count() > 80 {
                error = Some("广告标题需为 1–80 字。");
            } else {
                state.title = text.to_string();
                state.step = "url".to_string();
            }
        }
        "url" => {
            if text.is_empty()
                || text.chars().count() > 500
                || !(text.starts_with("https://") || text.starts_with("http://"))
            {
                error = Some("链接需以 http:// 或 https:// 开头，且不超过 500 字。");
            } else {
                state.target_url = text.to_string();
                state.step = if state.edit_order_id.is_some() {
                    "confirm".to_string()
                } else if ad_kind_uses_keyword(&slot.kind) {
                    "keyword".to_string()
                } else {
                    ad_order_step_before_external(&slot).to_string()
                };
            }
        }
        "keyword" => {
            let keyword = if text == "-" { "" } else { text };
            if ad_kind_requires_keyword(&slot.kind) && keyword.is_empty() {
                error = Some("该广告位必须填写关键词/品牌词。");
            } else if keyword.chars().count() > 80 {
                error = Some("关键词不超过 80 字。");
            } else {
                state.keyword = keyword.to_string();
                state.step = ad_order_step_after_keyword(&slot, keyword).to_string();
            }
        }
        "match_mode" => {
            let mode = match text.to_ascii_lowercase().as_str() {
                "1" | "模糊" | "broad" | "b" => Some("broad"),
                "2" | "精确" | "exact" | "e" => Some("exact"),
                _ => None,
            };
            if let Some(mode) = mode {
                state.match_mode = mode.to_string();
                state.step = ad_order_step_before_external(&slot).to_string();
            } else {
                error = Some("请发送 1（模糊匹配）或 2（精确匹配）。");
            }
        }
        "target_chat" => {
            if !ad_target_chat_valid(text) {
                error = Some("目标须为数字群 ID 或 @频道/群组用户名。");
            } else {
                state.target_chat = text.to_string();
                state.step = "content".to_string();
            }
        }
        "content" => {
            let content = if text == "-" { "" } else { text };
            if content.chars().count() > 1000 {
                error = Some("广告文案不超过 1000 字。");
            } else {
                state.content = content.to_string();
                state.step = "confirm".to_string();
            }
        }
        _ => {
            ctx.inputs.remove(uid);
            clear_ad_order_draft(ctx, uid).await;
            bot.send_message(msg.chat.id, "下单状态异常，请返回广告中心重新开始。")
                .await?;
            return Ok(());
        }
    }
    if let Some(message) = error {
        ctx.inputs.remove(uid);
        let prompt = format!(
            "⚠️ {message}\n\n{}",
            ad_order_prompt(&state.step, &slot, &state)
        );
        let sent = bot
            .send_message(msg.chat.id, prompt)
            .parse_mode(ParseMode::Html)
            .disable_link_preview(true)
            .reply_markup(ad_order_cancel_markup(&state.request_key))
            .await?;
        ctx.inputs.set(
            uid,
            PendingInput::new(InputKind::AdOrderDraft, msg.chat.id.0, sent.id.0),
        );
        return Ok(());
    }
    if !save_ad_order_draft(ctx, uid, &state).await {
        ctx.inputs.remove(uid);
        bot.send_message(msg.chat.id, "下单会话保存失败，请稍后重试。").await?;
        return Ok(());
    }
    send_ad_order_prompt(bot, ctx, msg.chat.id, uid, &slot, &state).await?;
    Ok(())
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
        env_bot_usernames: Vec::new(),
        preview: true,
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
        "discover.categories" => crate::pages::render_discover_categories(ctx, uid, 0).await,
        "ads.keyword_price" => {
            if arg.is_empty() {
                crate::pages::render_keyword_ad_home(ctx).await
            } else {
                crate::pages::render_keyword_rank_page(ctx, uid, arg).await
            }
        }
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
        "earn.invite" => crate::pages::render_earn_share(ctx, uid, "a:nav.start").await,
        "earn.badge" => crate::pages::render_earn_badge(ctx),
        "earn.bio" => crate::pages::render_earn_bio(ctx),
        "earn.follow" => crate::pages::render_earn_follow(ctx, uid).await,
        "wallet.withdraw" => crate::pages::render_wallet_withdraw(ctx, uid).await,
        "ads.center" => crate::pages::render_ads_center(ctx, uid, arg).await,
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
/// 模拟器搜索请求构造（唯一实现）：与真实 Bot 使用同一 SearchRequest 字段语义。
#[allow(clippy::too_many_arguments)]
fn preview_search_request(
    ctx: &BotRuntimeContext,
    uid: i64,
    raw_query: &str,
    cat: &str,
    vsub: &str,
    sort: &str,
    cursor: Option<String>,
    kind: &str,
    minor: bool,
) -> SearchRequest {
    let (branch_filter, kind_from_legacy) = match cat {
        "" | "all" => (None, None),
        "video" => (Some("content".to_string()), Some("video")),
        other => (Some(other.to_string()), None),
    };
    let kind_eff: &str = if !kind.is_empty() && kind != "all" {
        kind
    } else {
        kind_from_legacy.unwrap_or("")
    };
    let mut facets = std::collections::BTreeMap::new();
    if !kind_eff.is_empty() {
        facets.insert("kind".to_string(), kind_eff.to_string());
    }
    let parsed_vsub = VideoSubFilter::from_code(vsub);
    let declared = sousou_algo::vertical::current()
        .quick_filters()
        .iter()
        .any(|(c, _)| *c == vsub);
    let video_filter = if vsub == "all" || parsed_vsub.code() == vsub || declared {
        parsed_vsub
    } else {
        VideoSubFilter::All
    };
    SearchRequest {
        raw_query: raw_query.to_string(),
        category_filter: DocKind::from_str_lossy(cat),
        branch_filter,
        video_filter,
        facets,
        minor_filter: minor,
        sort_mode: SortMode::from_code(sort),
        cursor,
        page_size: 8,
        tg_user_id: if uid > 0 { Some(uid) } else { None },
        source_group_id: None,
        bot_profile: ctx.endpoint.profile_mode,
        bot_username: ctx.endpoint.username.clone(),
        explain: false,
        record_search_log: false,
        search_task_id: None,
        entry_kind: EntryKind::AdminPreview.as_str().to_string(),
        traffic_token: None,
        identity_source: IdentitySource::SystemPreview.as_str().to_string(),
    }
}

async fn render_preview_search(ctx: &BotRuntimeContext, req: &SearchRequest, qid: &str) -> PageView {
    match ctx.engine.search(req.clone()).await {
        Ok(resp) => render_search_page(&resp, req, qid, None, None, PageContext::Private),
        Err(SousouError::SafetyBlocked(_)) => PageView::new("", "⛔ 查询包含平台违禁红线词汇，已拦截。")
            .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
        Err(e) => PageView::new("", format!("搜索暂时不可用：{}", html_escape(&e.to_string())))
            .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
    }
}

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
            "discover.categories" => render_discover_categories(&ctx, uid, 0).await,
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
            "key" => {
                let arg = command_args(input, "/key").unwrap_or("").trim();
                if arg.is_empty() {
                    render_keyword_ad_home(&ctx).await
                } else {
                    render_keyword_rank_page(&ctx, uid, arg).await
                }
            },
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
    let req = preview_search_request(&ctx, uid, input, "all", "all", "rel", None, "all", false);
    let page = render_preview_search(&ctx, &req, &query_token(input)).await;
    Some(preview_page_view(&page, &ctx.brand))
}

/// 编排页/模拟器：按真实 `s:` 回调状态（分类/筛选/排序/分页）重渲染搜索结果页（只读，无副作用）。
pub async fn simulate_bot_search_callback(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    text: &str,
    callback: &str,
) -> Option<MenuPreviewPage> {
    let input = text.trim();
    if input.is_empty() {
        return None;
    }
    let parsed = crate::render::parse_search_callback(callback)?;
    let brand = crate::brand::load(&engine).await;
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand);
    let req = preview_search_request(
        &ctx,
        uid,
        input,
        parsed.cat,
        parsed.vsub,
        parsed.sort,
        parsed.cursor.map(str::to_string),
        parsed.kind,
        parsed.minor,
    );
    let page = render_preview_search(&ctx, &req, parsed.qid).await;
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
            env_bot_usernames: Vec::new(),
            preview: false,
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
        assert!(invite.contains("start=t") && !invite.contains("start=a_"), "{invite}");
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
        assert!(ekb.inline_keyboard.is_empty(), "earn share entry comes from menu tree child node");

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
        let (text, kb) = tg(render_discover_categories(&ctx, 42, 0).await);
        assert!(text.contains("发现更多"), "{text}");
        assert!(text.contains("选择你感兴趣的类别"), "{text}");
        assert!(text.contains("星际穿越"), "top recommendation is clickable: {text}");
        assert!(text.contains("start=t"), "recommendation uses traffic token deep link: {text}");
        assert_eq!(kb.inline_keyboard.len(), 11); // refresh + 27 / 3 = 9 rows + back
        let first: Vec<&str> = kb.inline_keyboard[1]
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(first, vec!["🔍 同城交友", "🔞 成人内容", "🧩 兴趣社区"]);
        assert_eq!(
            kb.inline_keyboard[1][0].kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData("a:discover.categories:0".into())
        );
        let refresh = &kb.inline_keyboard[0][0];
        assert_eq!(refresh.text, "🔄 换一批");
        assert_eq!(
            refresh.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData("a:discover.categories:r:1".into())
        );
        assert!(kb
            .inline_keyboard
            .last()
            .unwrap()
            .iter()
            .any(|b| b.text == "🔙 返回"));
    }

    #[tokio::test]
    async fn discover_page_exposes_feedback_and_records_entity_impressions() {
        let ctx = test_ctx().await;
        ctx.engine
            .storage
            .save_ranking_snapshot(
                "channel",
                &serde_json::json!([
                    {"peer_id": -1001, "title": "测试频道", "username": "testchan", "tier": "d", "score": 9.0}
                ]),
            )
            .await
            .unwrap();
        let (text, kb) = tg(render_discover_categories(&ctx, 42, 0).await);
        assert!(text.contains("测试频道"), "{text}");
        let feedback = kb.inline_keyboard.iter().flatten().any(|b| {
            matches!(
                &b.kind,
                teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                    if d == "a:discover.feedback:0:-1001"
            )
        });
        assert!(feedback, "entity recommendation must expose a feedback button");
        // 曝光回写：本次展示的实体逐条写入统一 traffic_events。
        let events = ctx
            .engine
            .storage
            .list_user_traffic_events(42, None, 50)
            .await
            .unwrap();
        assert!(
            events.iter().any(|e| {
                e.event_type == TRAFFIC_EVENT_IMPRESSION
                    && e.surface == "bot_discovery"
                    && e.target_kind == "peer"
                    && e.target_ref == "-1001"
            }),
            "entity impression event missing: {events:?}"
        );
    }

    #[tokio::test]
    async fn discover_category_shows_only_actual_hit_keywords_sorted_by_count() {
        let ctx = test_ctx().await;
        let cat = ctx.engine.storage.list_hot_categories().await.unwrap()[0].clone();
        for (kw, times) in [("同城交友", 1), ("同城群", 3), ("附近交友", 5)] {
            for _ in 0..times {
                ctx.engine
                    .storage
                    .record_search_log(None, None, "test_bot", kw, "all", 1, 10, "private")
                    .await
                    .unwrap();
            }
            ctx.engine
                .storage
                .upsert_hot_keyword_meta(&HotKeywordMeta {
                    keyword: kw.to_string(),
                    category_id: Some(cat.id),
                    enabled: true,
                    sort: 0,
                })
                .await
                .unwrap();
        }
        let (text, kb) = tg(render_discover_keywords(&ctx, 42, Some(0)).await);
        assert!(text.contains("按触发次数排序的命中关键词"), "{text}");
        assert!(text.contains("同城交友"), "{text}");
        let first: Vec<&str> = kb.inline_keyboard[0]
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(first, vec!["附近交友", "同城群", "同城交友"]);
        // 关键词按钮是统一 traffic token 深链，点它才真正搜索。
        match &kb.inline_keyboard[0][0].kind {
            teloxide::types::InlineKeyboardButtonKind::Url(url) => {
                assert!(url.as_str().contains("start=t"), "{url}");
            }
            other => panic!("expected url button, got {other:?}"),
        }
        let last = kb.inline_keyboard.last().unwrap();
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].text, "🔙 返回");

        // 没有实际命中记录的分类不展示分类种子词表兜底。
        let (empty_text, empty_kb) = tg(render_discover_keywords(&ctx, 42, Some(1)).await);
        assert!(empty_text.contains("该分类暂无命中关键词"), "{empty_text}");
        assert_eq!(empty_kb.inline_keyboard.len(), 1);
        assert_eq!(empty_kb.inline_keyboard[0][0].text, "🔙 返回");
    }

    #[tokio::test]
    async fn discover_page_has_no_builtin_fallback_when_categories_are_deleted() {
        let ctx = test_ctx().await;
        for c in ctx.engine.storage.list_hot_categories().await.unwrap() {
            ctx.engine.storage.delete_hot_category(&c.slug).await.unwrap();
        }
        let (text, kb) = tg(render_discover_categories(&ctx, 42, 0).await);
        assert!(text.contains("暂无分类"), "{text}");
        assert_eq!(kb.inline_keyboard.len(), 2); // refresh + back
        assert_eq!(kb.inline_keyboard[0][0].text, "🔄 换一批");
        assert_eq!(kb.inline_keyboard[1][0].text, "🔙 返回");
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
    async fn simulator_search_callback_replays_state_from_s_callback() {
        let ctx = test_ctx().await;
        sousou_index::seed::seed_demo_ecosystem(&ctx.engine).await.unwrap();
        let page = simulate_bot_search_callback(
            ctx.engine.clone(),
            None,
            "test_bot",
            None,
            0,
            "Web3 链上阿尔法",
            "s:previewqid:all:all:new::all:1",
        )
        .await
        .expect("preview search callback");
        assert!(page.text.contains("Web3 链上阿尔法"), "{}", page.text);
        let controls = page
            .rows
            .iter()
            .find(|r| r.iter().any(|b| b.text.contains("过滤")))
            .expect("controls row");
        let labels: Vec<&str> = controls.iter().map(|b| b.text.as_str()).collect();
        assert!(labels.iter().any(|l| l.contains("综合")), "{labels:?}");
        assert!(labels.iter().any(|l| l.contains("返回首页")), "{labels:?}");
    }

    #[tokio::test]
    async fn rank_overview_renders_four_tabs_in_one_row_and_defaults_to_newcomer() {
        let ctx = test_ctx().await;
        let page = render_rank_overview(&ctx).await;
        let text = page.body.clone();

        // 四榜 tab 必须同一行，且默认选中新秀榜。
        let tabs = &page.rows[0];
        assert_eq!(tabs.len(), 4, "four board tabs share one row");
        let labels: Vec<&str> = tabs.iter().map(|b| b.text.as_str()).collect();
        assert!(labels[0].contains("新秀榜") && labels[0].starts_with('✓'), "{labels:?}");
        for name in ["频道榜", "群组榜", "内容榜"] {
            assert!(labels.iter().any(|l| l.contains(name)), "missing {name}: {labels:?}");
        }
        assert!(text.contains("⭐ 新秀榜"), "{text}");
        for board in ["newcomer", "channel", "group", "video"] {
            let expected = format!("a:ranking.board:{board}:all:rel:0:1");
            assert!(tabs.iter().any(|b| b.target == expected), "missing {expected}: {tabs:?}");
        }

        // 默认未选中内容榜：不出现内容子榜行；控制行只有 最新 · 过滤 · 返回首页（无下一页）。
        assert_eq!(page.rows.len(), 2, "tabs + controls only (no data, no next page)");
        let controls = page.rows.last().unwrap();
        let labels: Vec<&str> = controls.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["🆕 最新", "🔞 过滤", "🏠 返回首页"], "{labels:?}");
        assert_eq!(controls[2].target, "a:nav.start");
        assert_eq!(controls[0].target, "a:ranking.board:newcomer:all:new:0:1");
    }

    #[tokio::test]
    async fn rank_content_board_loads_sub_row_and_switches_heading() {
        let ctx = test_ctx().await;
        let total = render_rank_board(&ctx, "video").await;
        assert!(total.body.contains("🎉 内容总榜"), "{}", total.body);
        // 内容子榜行向上展开：位于四榜 tab 行上方。
        let subs = &total.rows[0];
        assert_eq!(subs.len(), 5, "video/photo/music/message/file row above tabs");
        let labels: Vec<&str> = subs.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["🎬 视频", "🖼️ 图片", "🎧 音乐", "💬 消息", "📁 文件"], "{labels:?}");
        assert!(subs.iter().any(|b| b.target == "a:ranking.board:video:photo:rel:0:1"));
        let tabs = &total.rows[1];
        assert_eq!(tabs.len(), 4);
        assert!(tabs[3].text.starts_with('✓'));
        assert!(tabs[3].text.contains("内容榜"));

        let photo = render_rank_board(&ctx, "video:photo:rel:0:1").await;
        assert!(photo.body.contains("🖼️ 图片榜"), "{}", photo.body);
        assert!(photo.rows[0].iter().any(|b| b.text.starts_with('✓') && b.text.contains("图片")));
        assert!(photo.rows[1].iter().any(|b| b.text.contains("内容榜") && b.text.starts_with('✓')));

        // 切换到其他榜单时不保留内容子榜行。
        let channel = render_rank_board(&ctx, "channel").await;
        assert_eq!(channel.rows.len(), 2, "channel board has no content sub row");
        assert!(channel.body.contains("📣 频道榜"), "{}", channel.body);
    }

    #[tokio::test]
    async fn rank_board_toggles_sort_filter_and_only_shows_next_when_more_pages() {
        let ctx = test_ctx().await;
        let items: Vec<serde_json::Value> = (0..12)
            .map(|i| {
                serde_json::json!({
                    "title": format!("条目{i}"),
                    "username": format!("peer_{i}"),
                    "member_count": 100 + i,
                    "grade": "E",
                    "is_nsfw": i == 0,
                    "activity_at": format!("2026-12-{:02}T00:00:00+00:00", i + 1),
                })
            })
            .collect();
        ctx.engine
            .storage
            .save_ranking_snapshot("newcomer", &serde_json::Value::Array(items))
            .await
            .unwrap();

        let first = render_rank_board(&ctx, "newcomer:all:rel:0:1").await;
        assert!(first.body.contains("第 1/2 页"), "{}", first.body);
        let controls: Vec<&str> = first.rows.last().unwrap().iter().map(|b| b.text.as_str()).collect();
        assert_eq!(controls, vec!["🆕 最新", "🔞 过滤", "下一页", "🏠 返回首页"], "{controls:?}");
        assert_eq!(first.rows.last().unwrap()[2].target, "a:ranking.board:newcomer:all:rel:0:2");

        let second = render_rank_board(&ctx, "newcomer:all:rel:0:2").await;
        assert!(second.body.contains("11. "), "{}", second.body);
        let controls: Vec<&str> = second.rows.last().unwrap().iter().map(|b| b.text.as_str()).collect();
        assert_eq!(controls, vec!["🆕 最新", "🔞 过滤", "🏠 返回首页"], "last page hides 下一页: {controls:?}");

        let latest = render_rank_board(&ctx, "newcomer:all:new:0:1").await;
        assert!(latest.body.contains("1. <b>条目11</b>"), "{}", latest.body);
        assert_eq!(latest.rows.last().unwrap()[0].text, "♻️ 综合");
        assert_eq!(latest.rows.last().unwrap()[0].target, "a:ranking.board:newcomer:all:rel:0:1");

        let filtered = render_rank_board(&ctx, "newcomer:all:rel:1:1").await;
        assert!(!filtered.body.contains("条目0"), "NSFW item filtered: {}", filtered.body);
        assert_eq!(filtered.rows.last().unwrap()[1].text, "🔄 过滤");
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
        let ad_args: Vec<&str> = items
            .iter()
            .filter(|m| {
                m.kind == "capability"
                    && m.payload.get("capability").and_then(|v| v.as_str()) == Some("ads.center")
            })
            .filter_map(|m| m.payload.get("args").and_then(|v| v.as_str()))
            .collect();
        assert_eq!(ad_args.len(), 6, "six marketing buttons map to six catalog kinds");
        for kind in [
            "keyword_rank",
            "brand_cert",
            "search_top_carousel",
            "search_bottom_button",
            "group_pinned_carousel",
            "channel_ad",
        ] {
            assert!(ad_args.contains(&kind), "missing ads.center args={kind}");
        }
    }

    #[tokio::test]
    async fn default_root_menu_matches_soso_eight_entries_plus_clone_last_row() {
        let ctx = test_ctx().await;
        let page = start_page(&ctx).await;
        let labels: Vec<String> = page.rows.iter().flatten().map(|b| b.text.clone()).collect();
        assert_eq!(
            labels,
            vec![
                "🔥 热搜", "🧭 发现", "🏆 群频道榜", "👤 我的",
                "🤝 帮助", "🎁 赚钱", "👥 群组管理", "📣 频道管理",
                "🤖 克隆机器人",
            ],
            "根菜单 = SOSO 采集版 4 行 × 2 列 + 克隆机器人独占最后一行"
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
        assert_eq!(root.rows.iter().map(|r| r.len()).collect::<Vec<_>>(), vec![2, 2, 2, 2, 1]);
        assert_eq!(root.rows[0][0].node_id.is_some(), true, "root preview rows carry node ids");
        let all = ctx.engine.storage.list_menu_items().await.unwrap();
        assert!(
            !all.iter().any(|m| m.parent_id.is_some()
                && m.payload.get("page").and_then(|v| v.as_str()) == Some("me_clone_bot")),
            "克隆机器人不再挂在「我的」子菜单"
        );
    }

    #[tokio::test]
    async fn cloned_bot_clone_entry_deep_links_to_main_bot_with_traffic_token() {
        let mut ctx = test_ctx().await;
        ctx.endpoint.username = "clone_bot".into();
        ctx.owner_tg_uid = Some(42);
        ctx.env_bot_usernames = vec!["main_bot".into()];
        let actor = ActorContext::new(
            Some(42),
            IdentitySource::TelegramMessage,
            0,
            "clone_bot",
            Some(42),
            ChatKind::Private,
            EntryKind::BotPrivate,
            "tester",
        );
        let page = start_page(&ctx).await;
        assert!(page.rows.iter().flatten().any(|b| b.text == "🤖 克隆机器人"));
        let (_, kb) = crate::render_frame::page_parts_tracked(
            &ctx,
            &actor,
            actor.entry_kind,
            &TrafficRef::default(),
            page,
        )
        .await;
        let button = kb
            .inline_keyboard
            .iter()
            .flatten()
            .find(|b| b.text == "🤖 克隆机器人")
            .expect("clone button present on cloned bot root menu");
        let teloxide::types::InlineKeyboardButtonKind::Url(url) = &button.kind else {
            panic!("cloned bot clone entry must be a URL deep link: {:?}", button.kind);
        };
        let link = url.as_str();
        assert!(link.starts_with("https://t.me/main_bot?start=t"), "{link}");
        let token = link.split("start=").nth(1).unwrap();
        let row = ctx.engine.storage.get_traffic_token(token).await.unwrap().unwrap();
        assert_eq!(row.purpose, "clone_bot");
        assert_eq!(row.target_ref, "main_bot");
        assert_eq!(row.creator_tg_uid, 42);
        assert_eq!(row.bot_username, "clone_bot");
    }

    #[tokio::test]
    async fn cloned_bot_clone_entry_is_hidden_when_no_system_bot_can_redirect() {
        let mut ctx = test_ctx().await;
        ctx.endpoint.username = "clone_bot".into();
        ctx.owner_tg_uid = Some(42);
        let actor = ActorContext::new(
            Some(42),
            IdentitySource::TelegramMessage,
            0,
            "clone_bot",
            Some(42),
            ChatKind::Private,
            EntryKind::BotPrivate,
            "tester",
        );
        let page = start_page(&ctx).await;
        let (_, kb) =
            crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page)
                .await;
        assert!(
            kb.inline_keyboard
                .iter()
                .flatten()
                .all(|b| b.text != "🤖 克隆机器人"),
            "unresolvable clone entry must not stay as a dead button"
        );
    }

    #[tokio::test]
    async fn clone_page_opens_directly_on_system_bot_and_is_blocked_on_cloned_bot() {
        let ctx = test_ctx().await;
        let page = try_render_tree_page(&ctx, 42, "测试用户", crate::sub_bot::CLONE_BOT_PAGE)
            .await
            .expect("system bot clone page");
        let labels = page_labels(&page);
        assert_eq!(labels, vec!["🔙 返回"], "clone page keeps only the menu back row: {labels:?}");
        let text = page_text(&page);
        assert!(text.contains("克隆搜搜机器人"), "{text}");
        assert!(!text.contains("开始克隆"), "no extra start-clone step: {text}");
        assert!(text.contains("@BotFather"), "{text}");
        assert!(text.contains("@test_bot"), "{text}");
        assert!(text.contains("https://t.me/newbot/test_bot/bot"), "{text}");
        assert!(text.contains("https://t.me/BotFather?start=newbot"), "{text}");
        assert!(text.contains("https://t.me/BotFather?start=setuserpic"), "{text}");
        let mut cloned = ctx.clone();
        cloned.owner_tg_uid = Some(42);
        assert!(
            try_render_tree_page(&cloned, 42, "测试用户", crate::sub_bot::CLONE_BOT_PAGE)
                .await
                .is_none(),
            "cloned bot must not open clone page through forged menu callback"
        );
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

    #[tokio::test]
    async fn ads_center_renders_catalog_then_enabled_slots() {
        let ctx = test_ctx().await;
        let (root_text, root_kb) = tg(render_ads_center(&ctx, 42, "").await);
        assert!(root_text.contains("营销中心"), "{root_text}");
        let type_buttons = root_kb
            .inline_keyboard
            .iter()
            .flatten()
            .filter(|b| match &b.kind {
                teloxide::types::InlineKeyboardButtonKind::CallbackData(d) => {
                    d.starts_with("a:ads.center:") && d.matches(':').count() == 2
                }
                _ => false,
            })
            .count();
        assert_eq!(type_buttons, 6, "catalog renders exactly six ad kinds");

        let mut keyword_slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
            .unwrap();
        keyword_slot.enabled = true;
        ctx.engine.storage.upsert_ad_slot(&keyword_slot).await.unwrap();
        let (keyword_text, _) = tg(render_ads_center(&ctx, 42, AD_KIND_KEYWORD_RANK).await);
        assert!(keyword_text.contains("关键词排名广告"), "{keyword_text}");
        assert!(keyword_text.contains("/key 关键词"), "{keyword_text}");

        let mut slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_SEARCH_TOP_CAROUSEL)
            .unwrap();
        slot.enabled = true;
        slot.price_cents = 1234;
        let saved = ctx.engine.storage.upsert_ad_slot(&slot).await.unwrap();
        let (kind_text, kind_kb) = tg(render_ads_center(&ctx, 42, AD_KIND_SEARCH_TOP_CAROUSEL).await);
        assert!(kind_text.contains("搜索结果顶部轮播广告"), "{kind_text}");
        assert!(kind_kb.inline_keyboard.iter().flatten().any(|b| {
            b.text.contains("12.34 USDT")
                && matches!(
                    &b.kind,
                    teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                        if d == &format!("a:ads.center:buy:{}", saved.id)
                )
        }));
    }

    #[tokio::test]
    async fn ad_order_page_switches_between_recharge_and_pay_by_balance() {
        let ctx = test_ctx().await;
        let mut slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_SEARCH_TOP_CAROUSEL)
            .unwrap();
        slot.enabled = true;
        slot.price_cents = 300;
        slot.capacity = 2;
        let slot = ctx.engine.storage.upsert_ad_slot(&slot).await.unwrap();
        let draft = AdOrderDraft {
            slot_id: slot.id,
            request_key: "order-page-balance".into(),
            title: "余额感知订单".into(),
            target_url: "https://t.me/example".into(),
            keyword: "alpha".into(),
            ..Default::default()
        };
        let order = ctx.engine.storage.create_ad_order(42, &draft).await.unwrap();
        assert_eq!(order.status, AD_ORDER_PENDING_PAYMENT);

        let (poor_text, poor_kb) = tg(
            render_ad_order_page(&ctx, 42, order.id)
                .await
                .expect("order page"),
        );
        assert!(poor_text.contains("立即充值") || poor_text.contains("余额不足"), "{poor_text}");
        assert!(poor_kb.inline_keyboard.iter().flatten().any(|b| matches!(
            &b.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                if d == &format!("a:ads.center:recharge:{}", order.id)
        )));

        ctx.engine
            .storage
            .credit_ad_wallet(42, 300, "deposit:order-page", "recharge")
            .await
            .unwrap();
        let (rich_text, rich_kb) = tg(
            render_ad_order_page(&ctx, 42, order.id)
                .await
                .expect("order page"),
        );
        assert!(rich_text.contains("立即支付"), "{rich_text}");
        assert!(rich_kb.inline_keyboard.iter().flatten().any(|b| matches!(
            &b.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                if d == &format!("a:ads.center:pay:{}", order.id)
        )));

        let paid = ctx.engine.storage.pay_ad_order(order.id, 42).await.unwrap();
        assert_eq!(paid.status, AD_ORDER_PENDING_REVIEW);
        let (paid_text, _) = tg(
            render_ad_order_page(&ctx, 42, order.id)
                .await
                .expect("order page"),
        );
        assert!(paid_text.contains("待审核"), "{paid_text}");
        assert!(render_ad_order_page(&ctx, 43, order.id).await.is_none());
    }

    #[tokio::test]
    async fn keyword_rank_page_quote_and_reminder_flow() {
        let ctx = test_ctx().await;
        let mut slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
            .unwrap();
        slot.enabled = true;
        slot.price_cents = 1_000;
        slot.duration_days = 30;
        slot.rank_prices_cents = (1..=10).map(|n| n * 1_000).collect();
        let slot = ctx.engine.storage.upsert_ad_slot(&slot).await.unwrap();

        for _ in 0..2 {
            ctx.engine
                .storage
                .record_search_log(None, None, "test_bot", "Alpha", "all", 1, 10, "private")
                .await
                .unwrap();
        }
        let (text, kb) = tg(render_keyword_rank_page(&ctx, 42, "Alpha").await);
        assert!(text.contains("Alpha"), "{text}");
        assert!(text.contains("第2名 · 20.00 USDT/月"), "{text}");
        assert!(kb.inline_keyboard.iter().flatten().any(|b| matches!(
            &b.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                if d.starts_with("a:ads.keyword:buy:")
        )));

        let order = quote_keyword_rank_order(
            ctx.engine.storage.as_ref(),
            &slot,
            42,
            "Alpha",
            2,
            Utc::now(),
        )
        .await
        .unwrap();
        assert_eq!(order.price_cents, 2_000);
        assert!(order.quote_expires_at.is_some());
        let (quote_text, quote_kb) = tg(render_keyword_rank_quote(&ctx, 42, order.id).await);
        assert!(quote_text.contains("24小时"), "{quote_text}");
        assert!(quote_kb.inline_keyboard.iter().flatten().any(|b| {
            b.text.contains("确认支付")
                && matches!(
                    &b.kind,
                    teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                        if d == &format!("a:ads.center:order:{}", order.id)
                )
        }));

        let active_draft = AdOrderDraft {
            slot_id: slot.id,
            request_key: "kwrank:active".into(),
            title: "关键词排名".into(),
            target_url: "https://t.me/example".into(),
            keyword: "Alpha".into(),
            rank_position: Some(1),
            ..Default::default()
        };
        let active_order = ctx.engine.storage.create_ad_order(42, &active_draft).await.unwrap();
        ctx.engine
            .storage
            .credit_ad_wallet(42, 10_000, "dep:kwrank", "test")
            .await
            .unwrap();
        let paid = ctx.engine.storage.pay_ad_order(active_order.id, 42).await.unwrap();
        let active = ctx
            .engine
            .storage
            .review_ad_order(paid.id, true, "ok")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.status, AD_ORDER_ACTIVE);

        let (sold_text, sold_kb) = tg(render_keyword_rank_page(&ctx, 42, "Alpha").await);
        assert!(sold_text.contains("已售"), "{sold_text}");
        assert!(sold_kb
            .inline_keyboard
            .iter()
            .flatten()
            .any(|b| b.text.contains("到期提醒")));

        set_keyword_rank_reminder(ctx.engine.storage.as_ref(), 42, "Alpha", 1, true)
            .await
            .unwrap();
        let (remind_text, remind_kb) = tg(render_keyword_rank_reminder(&ctx, 42, "Alpha", 1, true).await);
        assert!(remind_text.contains("已订阅广告位到期提醒"), "{remind_text}");
        assert!(remind_kb
            .inline_keyboard
            .iter()
            .flatten()
            .any(|b| b.text == "取消到期提醒"));
    }

    #[tokio::test]
    async fn keyword_rank_paid_order_exposes_edit_creative_and_reuses_order_fields() {
        let ctx = test_ctx().await;
        let mut slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
            .unwrap();
        slot.enabled = true;
        slot.rank_prices_cents = (1..=10).map(|n| n * 1_000).collect();
        let slot = ctx.engine.storage.upsert_ad_slot(&slot).await.unwrap();
        ctx.engine
            .storage
            .credit_ad_wallet(42, 10_000, "dep:edit-creative", "test")
            .await
            .unwrap();
        let order = quote_keyword_rank_order(
            ctx.engine.storage.as_ref(),
            &slot,
            42,
            "创意测试词",
            1,
            Utc::now(),
        )
        .await
        .unwrap();
        let paid = ctx.engine.storage.pay_ad_order(order.id, 42).await.unwrap();
        assert_eq!(paid.status, AD_ORDER_PENDING_REVIEW);

        let (text, kb) = tg(
            render_ad_order_page(&ctx, 42, paid.id)
                .await
                .expect("order page"),
        );
        assert!(text.contains("编辑创意"), "{text}");
        assert!(kb.inline_keyboard.iter().flatten().any(|b| matches!(
            &b.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                if d == &format!("a:ads.center:creative:{}", paid.id)
        )));

        let edited = ctx
            .engine
            .storage
            .update_ad_order_creative(
                paid.id,
                42,
                "关键词排名广告",
                "https://t.me/keyword_rank_creative",
                "",
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(edited.target_url, "https://t.me/keyword_rank_creative");
        let (edited_text, _) = tg(
            render_ad_order_page(&ctx, 42, paid.id)
                .await
                .expect("order page"),
        );
        assert!(edited_text.contains("https://t.me/keyword_rank_creative"), "{edited_text}");
        let active = ctx
            .engine
            .storage
            .review_ad_order(paid.id, true, "ok")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.status, AD_ORDER_ACTIVE);
    }

    #[test]
    fn ad_order_flow_step_machine_skips_fields_not_applicable_to_kind() {
        let keyword_slot = default_ad_slots()
            .into_iter()
            .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
            .unwrap();
        assert!(ad_kind_uses_keyword(&keyword_slot.kind));
        assert_eq!(ad_order_step_after_keyword(&keyword_slot, "alpha"), "match_mode");
        assert_eq!(ad_order_step_before_external(&keyword_slot), "confirm");

        let mut ext = default_ad_slots()
            .into_iter()
            .find(|s| s.kind == AD_KIND_CHANNEL_AD)
            .unwrap();
        assert!(!ad_kind_uses_keyword(&ext.kind));
        assert_eq!(ad_order_step_before_external(&ext), "target_chat");
        ext.target_chat = "-100123456".into();
        assert_eq!(ad_order_step_before_external(&ext), "content");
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
